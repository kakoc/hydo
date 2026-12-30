//! Contrast runs (Milestone 570, tentative number; docs/design/contrast-runs.md): after a failure
//! is minimal, hydo runs a few small variations of its schedule, picked by the kind of failure,
//! and turns their outcomes into sentences of the account's likely cause. A power cut is
//! contrasted with a kill of every service at the same step and with the cut moved; a kill with
//! a graceful stop; a pause with a kill; a race with the same commands one at a time; a network
//! fault with each direction alone; a clock step with smaller steps and the other way.
//!
//! Everything here is a pure function of the schedule, a few facts of the failing run and the
//! contrasts' verdicts, except [`run_all`], which runs the variations as `hydo run` runs a
//! schedule, each into its own run directory. Every contrast is an ordinary run: `hydo run` of its
//! schedule gives the same run again, and `hydo repro` of its directory checks the fingerprint.
//! The failing run and every recorded fingerprint stay as they were.

use hydo_explore::advice::What;
use hydo_schedule::{
    Compose, Direction, GuestToken, HostToken, NetTarget, Netem, Pause, Schedule, SeedField, Target,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The file of a run directory (or of an exploration's problem) that keeps its contrasts.
pub const FILE: &str = "contrasts.json";
/// The folder of a run directory with one run directory per contrast.
pub const DIR: &str = "contrast";
/// The most contrasts of one failure.
pub const MOST: usize = 3;
/// How far a moved fault moves, in workload steps.
pub const MOVE: u64 = 2;
/// The time after which no further contrast starts, by default (seconds).
pub const BUDGET_S: u64 = 1800;

/// The kind of a failure, by its first fault and the run's requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cut,
    Kill,
    Pause,
    Clock,
    Network,
    Race,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Cut => "cut",
            Kind::Kill => "kill",
            Kind::Pause => "pause",
            Kind::Clock => "clock",
            Kind::Network => "network",
            Kind::Race => "race",
        }
    }
    fn of_word(w: &str) -> Option<Kind> {
        [
            Kind::Cut,
            Kind::Kill,
            Kind::Pause,
            Kind::Clock,
            Kind::Network,
            Kind::Race,
        ]
        .into_iter()
        .find(|k| k.word() == w)
    }
}

/// What a contrast changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A power cut: every service killed at the same step instead (the kernel keeps its page
    /// cache, so only what the processes held is lost).
    KillAtCut,
    /// A kill: a graceful stop (SIGTERM, then SIGKILL after 10 s) at the same step.
    Graceful,
    /// A pause: the service killed at the same step instead (it refuses connections, it does not
    /// hang).
    KillAtPause,
    /// The fault [`MOVE`] steps earlier.
    Earlier,
    /// The fault [`MOVE`] steps later.
    Later,
    /// A pause or a network fault of one step.
    Shorter,
    /// A clock step of a tenth of the size.
    SmallerStep,
    /// A clock step of one second.
    SmallestStep,
    /// The same clock step the other way.
    OtherWay,
    /// A network fault on one direction only (`O=...:req`).
    OneWayReq,
    /// A network fault on the other direction only (`O=...:resp`).
    OneWayResp,
    /// A race: the same commands one at a time.
    Serial,
    /// A race with a network fault: without the fault.
    WithoutFault,
}

const ROLES: [(Role, &str); 13] = [
    (Role::KillAtCut, "kill-at-cut"),
    (Role::Graceful, "graceful"),
    (Role::KillAtPause, "kill-at-pause"),
    (Role::Earlier, "earlier"),
    (Role::Later, "later"),
    (Role::Shorter, "shorter"),
    (Role::SmallerStep, "smaller-step"),
    (Role::SmallestStep, "smallest-step"),
    (Role::OtherWay, "other-way"),
    (Role::OneWayReq, "one-way-req"),
    (Role::OneWayResp, "one-way-resp"),
    (Role::Serial, "serial"),
    (Role::WithoutFault, "without-fault"),
];

impl Role {
    pub fn word(self) -> &'static str {
        ROLES.iter().find(|r| r.0 == self).map_or("", |r| r.1)
    }
    fn of_word(w: &str) -> Option<Role> {
        ROLES.iter().find(|r| r.1 == w).map(|r| r.0)
    }
}

/// One variation of the failing schedule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub role: Role,
    pub schedule: String,
    /// The step of the fault in the variation (a moved fault), or the clock step in seconds.
    pub value: Option<i64>,
}

/// The contrasts hydo picks for a failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub kind: Kind,
    /// The service the fault acts on, when it acts on one.
    pub service: Option<String>,
    /// The failing schedule's step of its fault, or its clock step in seconds.
    pub value: Option<i64>,
    /// What the network fault does, in its own words (`delay,20ms,reorder,18%`).
    pub netem: Option<String>,
    pub variants: Vec<Variant>,
}

/// What the failing run says about itself, for [`plan`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The services of the manifest, in its order.
    pub services: Vec<String>,
    /// The run's requests ran at the same moment (the account's `concurrent`).
    pub concurrent: bool,
    /// A test command sends several requests at once by itself: hydo cannot make them serial.
    pub sends_at_once: bool,
    /// The default composition's `p`, `q` and `r` (the run's `HYDO-COMPOSE plan W=-` line), for
    /// a schedule without `W=`.
    pub compose: Option<(u64, Option<u64>, u64)>,
}

/// The `HYDO-COMPOSE plan W=- seed=0 p=2 q=1 r=300 ...` line's p, q and r.
pub fn compose_of(console: &str) -> Option<(u64, Option<u64>, u64)> {
    let l = console
        .lines()
        .find(|l| l.starts_with("HYDO-COMPOSE plan W=- "))?;
    let f = |k: &str| {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix(k))
            .and_then(|v| v.parse::<u64>().ok())
    };
    Some((f("p=")?, f("q="), f("r=")?))
}

fn with_guest(s: &Schedule, i: usize, t: Option<GuestToken>) -> Schedule {
    let mut v = s.clone();
    match t {
        Some(t) => v.guest[i] = t,
        None => {
            v.guest.remove(i);
        }
    }
    v
}

/// The schedule's text when it parses back to itself (a service name that the language does not
/// take, for example, gives none).
fn checked(s: &Schedule) -> Option<String> {
    // the host controller runs one token of each of these letters (hydo-control's
    // `repeated_fault`): a kill in place of a power cut after a kill is no schedule
    let mut seen: Vec<char> = Vec::new();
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
                return None;
            }
            seen.push(t.letter());
        }
    }
    let t = s.to_string();
    Schedule::parse(&t).ok().filter(|p| p == s).map(|_| t)
}

/// The fault token that names the failure's kind: its index and the kind. A power cut wins over
/// the faults before it (InvoiceShelf's kill and cut), then a kill, a pause, a clock step and a
/// network fault, in that order; a run whose requests ran at once with no fault or a network
/// fault only is a race.
fn kind_of(s: &Schedule, f: &Facts) -> Option<(Kind, Option<usize>)> {
    let find = |p: &dyn Fn(&GuestToken) -> bool| s.guest.iter().position(p);
    if let Some(i) = find(&|t| matches!(t, GuestToken::Cut(_) | GuestToken::PowerLoss { .. })) {
        return Some((Kind::Cut, Some(i)));
    }
    if s.host.iter().any(|h| matches!(h, HostToken::Cf(_))) {
        return Some((Kind::Cut, None));
    }
    let net = find(&|t| matches!(t, GuestToken::Net { .. } | GuestToken::OneWay { .. }));
    let others = s.guest.iter().any(|t| {
        matches!(
            t,
            GuestToken::Kill { .. }
                | GuestToken::Pause(_)
                | GuestToken::Clock { .. }
                | GuestToken::TimedKill { .. }
                | GuestToken::LinkCut { .. }
        )
    });
    if f.concurrent && !others {
        return Some((Kind::Race, net));
    }
    if let Some(i) = find(&|t| matches!(t, GuestToken::Kill { .. })) {
        return Some((Kind::Kill, Some(i)));
    }
    if let Some(i) = find(&|t| matches!(t, GuestToken::Pause(Pause::Steps { .. }))) {
        return Some((Kind::Pause, Some(i)));
    }
    if let Some(i) = find(&|t| matches!(t, GuestToken::Clock { .. })) {
        return Some((Kind::Clock, Some(i)));
    }
    net.map(|i| (Kind::Network, Some(i)))
}

fn netem_text(n: &[Netem]) -> String {
    n.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// The contrasts of a failing schedule, at most [`MOST`]. None when hydo has none for its kind
/// (a failing disk, a fault it cannot vary).
pub fn plan(sched: &str, f: &Facts) -> Option<Plan> {
    let s = Schedule::parse(sched).ok()?;
    if matches!(
        s.disk(),
        hydo_schedule::Disk::IoErr(_) | hydo_schedule::Disk::Lying(_)
    ) {
        return None;
    }
    let (kind, at) = kind_of(&s, f)?;
    let mut p = Plan {
        kind,
        service: None,
        value: None,
        netem: None,
        variants: Vec::new(),
    };
    let add = |p: &mut Plan, role: Role, v: Schedule, value: Option<i64>| {
        if let Some(t) = checked(&v).filter(|t| t != sched) {
            if !p.variants.iter().any(|x| x.schedule == t) {
                p.variants.push(Variant {
                    role,
                    schedule: t,
                    value,
                });
            }
        }
    };
    let moved = |at: u64, low: u64| -> [Option<u64>; 2] {
        [at.checked_sub(MOVE).filter(|a| *a >= low), Some(at + MOVE)]
    };
    match (kind, at.map(|i| (i, s.guest[i].clone()))) {
        (Kind::Cut, Some((i, GuestToken::Cut(at)))) => {
            p.value = Some(at as i64);
            if f.services.len() >= 2 {
                let kill = GuestToken::Kill {
                    target: Target::List(f.services.clone()),
                    at,
                    down: 1,
                    term: false,
                };
                add(&mut p, Role::KillAtCut, with_guest(&s, i, Some(kill)), None);
            } else if let Some(one) = f.services.first() {
                let kill = GuestToken::Kill {
                    target: Target::Service(one.clone()),
                    at,
                    down: 1,
                    term: false,
                };
                add(&mut p, Role::KillAtCut, with_guest(&s, i, Some(kill)), None);
            }
            let [e, l] = moved(at, 1);
            if let Some(e) = e {
                add(
                    &mut p,
                    Role::Earlier,
                    with_guest(&s, i, Some(GuestToken::Cut(e))),
                    Some(e as i64),
                );
            }
            if let Some(l) = l {
                add(
                    &mut p,
                    Role::Later,
                    with_guest(&s, i, Some(GuestToken::Cut(l))),
                    Some(l as i64),
                );
            }
        }
        (
            Kind::Cut,
            Some((
                i,
                GuestToken::PowerLoss {
                    svc,
                    at,
                    down,
                    strict,
                },
            )),
        ) => {
            p.value = Some(at as i64);
            p.service = Some(svc.clone());
            let kill = GuestToken::Kill {
                target: Target::Service(svc.clone()),
                at,
                down,
                term: false,
            };
            add(&mut p, Role::KillAtCut, with_guest(&s, i, Some(kill)), None);
            for (role, a) in [Role::Earlier, Role::Later].into_iter().zip(moved(at, 0)) {
                if let Some(a) = a {
                    let t = GuestToken::PowerLoss {
                        svc: svc.clone(),
                        at: a,
                        down,
                        strict,
                    };
                    add(&mut p, role, with_guest(&s, i, Some(t)), Some(a as i64));
                }
            }
        }
        (
            Kind::Kill,
            Some((
                i,
                GuestToken::Kill {
                    target,
                    at,
                    down,
                    term,
                },
            )),
        ) => {
            p.value = Some(at as i64);
            p.service = Some(target.to_string());
            if !term {
                let t = GuestToken::Kill {
                    target: target.clone(),
                    at,
                    down,
                    term: true,
                };
                add(&mut p, Role::Graceful, with_guest(&s, i, Some(t)), None);
            }
            for (role, a) in [Role::Earlier, Role::Later].into_iter().zip(moved(at, 0)) {
                if let Some(a) = a {
                    let t = GuestToken::Kill {
                        target: target.clone(),
                        at: a,
                        down,
                        term,
                    };
                    add(&mut p, role, with_guest(&s, i, Some(t)), Some(a as i64));
                }
            }
        }
        (Kind::Pause, Some((i, GuestToken::Pause(Pause::Steps { target, at, steps })))) => {
            p.value = Some(at as i64);
            p.service = Some(target.to_string());
            let kill = GuestToken::Kill {
                target: target.clone(),
                at,
                down: steps,
                term: false,
            };
            add(
                &mut p,
                Role::KillAtPause,
                with_guest(&s, i, Some(kill)),
                None,
            );
            if steps > 1 {
                let t = GuestToken::Pause(Pause::Steps {
                    target: target.clone(),
                    at,
                    steps: 1,
                });
                add(&mut p, Role::Shorter, with_guest(&s, i, Some(t)), Some(1));
            }
            let t = GuestToken::Pause(Pause::Steps {
                target: target.clone(),
                at: at + MOVE,
                steps,
            });
            add(
                &mut p,
                Role::Later,
                with_guest(&s, i, Some(t)),
                Some((at + MOVE) as i64),
            );
        }
        (Kind::Clock, Some((i, GuestToken::Clock { at, delta }))) => {
            p.value = Some(delta);
            let sign = delta.signum();
            let tenth = delta / 10;
            if tenth.abs() > 1 {
                let t = GuestToken::Clock { at, delta: tenth };
                add(
                    &mut p,
                    Role::SmallerStep,
                    with_guest(&s, i, Some(t)),
                    Some(tenth),
                );
            }
            if delta.abs() > 1 {
                let t = GuestToken::Clock { at, delta: sign };
                add(
                    &mut p,
                    Role::SmallestStep,
                    with_guest(&s, i, Some(t)),
                    Some(sign),
                );
            }
            let t = GuestToken::Clock { at, delta: -delta };
            add(
                &mut p,
                Role::OtherWay,
                with_guest(&s, i, Some(t)),
                Some(-delta),
            );
        }
        (Kind::Network, Some((i, tok))) => {
            let (target, from, to, netem, dir) = match tok {
                GuestToken::Net {
                    target,
                    from,
                    to,
                    netem,
                } => (target, from, to, netem, None),
                GuestToken::OneWay {
                    target,
                    from,
                    to,
                    dir,
                    netem,
                } => (target, from, to, netem, Some(dir)),
                _ => return None,
            };
            p.service = Some(target.to_string());
            p.value = Some(from as i64);
            p.netem = Some(netem_text(&netem));
            let one_way = matches!(
                target,
                NetTarget::Service(_) | NetTarget::Link(..) | NetTarget::LinkAll(_)
            );
            if one_way {
                for (role, d) in [
                    (Role::OneWayReq, Direction::Req),
                    (Role::OneWayResp, Direction::Resp),
                ] {
                    if dir == Some(d) {
                        continue;
                    }
                    let t = GuestToken::OneWay {
                        target: target.clone(),
                        from,
                        to,
                        dir: d,
                        netem: netem.clone(),
                    };
                    add(&mut p, role, with_guest(&s, i, Some(t)), None);
                }
            }
            if to > from + 1 {
                let t = match dir {
                    None => GuestToken::Net {
                        target: target.clone(),
                        from,
                        to: from + 1,
                        netem: netem.clone(),
                    },
                    Some(d) => GuestToken::OneWay {
                        target: target.clone(),
                        from,
                        to: from + 1,
                        dir: d,
                        netem: netem.clone(),
                    },
                };
                add(&mut p, Role::Shorter, with_guest(&s, i, Some(t)), Some(1));
            }
        }
        (Kind::Race, net) => {
            if !f.sends_at_once {
                if let Some(v) = serial(&s, f) {
                    add(&mut p, Role::Serial, v, None);
                }
            }
            if let Some((i, tok)) = net {
                if let GuestToken::Net { netem, .. } | GuestToken::OneWay { netem, .. } = &tok {
                    p.netem = Some(netem_text(netem));
                }
                add(&mut p, Role::WithoutFault, with_guest(&s, i, None), None);
            }
        }
        _ => return None,
    }
    p.variants.truncate(MOST);
    (!p.variants.is_empty()).then_some(p)
}

/// The schedule with its commands one at a time: `W=` with `p1` (the shrinker's own "no
/// concurrency" candidate, which draws the same entries), the default composition written out
/// with `p1`, and `Q=1` for a stack client's concurrent requests.
fn serial(s: &Schedule, f: &Facts) -> Option<Schedule> {
    let mut v = s.clone();
    let mut changed = false;
    let mut has_w = false;
    for t in v.guest.iter_mut() {
        match t {
            GuestToken::Compose(c) => {
                has_w = true;
                match c {
                    Compose::Seed { fields, .. } => {
                        for x in fields.iter_mut() {
                            if let SeedField::P(n) = x {
                                if *n > 1 {
                                    *n = 1;
                                    changed = true;
                                }
                            }
                        }
                    }
                    Compose::Resolved(fields) => {
                        for x in fields.iter_mut() {
                            if let hydo_schedule::ResolvedField::P(n) = x {
                                if *n > 1 {
                                    *n = 1;
                                    changed = true;
                                }
                            }
                        }
                    }
                    Compose::Default => {
                        has_w = false;
                    }
                    Compose::Saved(_) => {}
                }
            }
            GuestToken::Concurrency { n, double } if *n > 1 => {
                *n = 1;
                *double = false;
                changed = true;
            }
            _ => {}
        }
    }
    if !has_w {
        if let Some((pp, q, r)) = f.compose.filter(|c| c.0 > 1) {
            let mut fields = vec![SeedField::P(1)];
            if let Some(q) = q {
                fields.push(SeedField::Q(q));
            }
            fields.push(SeedField::R(r));
            let w = GuestToken::Compose(Compose::Seed { seed: 0, fields });
            match v
                .guest
                .iter()
                .position(|t| matches!(t, GuestToken::Compose(_)))
            {
                Some(i) => v.guest[i] = w,
                None => v.guest.push(w),
            }
            let _ = pp;
            changed = true;
        }
    }
    changed.then_some(v)
}

// ------------------------------------------------------------------ outcomes

/// How a contrast ended, against the failing run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It passed: every check held.
    Passed,
    /// It failed the same way: the same check (or the same service did not start).
    Same,
    /// It failed another way.
    Other,
    /// It ended without a verdict of the checks (an error, a time limit).
    Error,
    /// A serial contrast whose requests still ran at the same moment.
    NotSerial,
    /// Not run: the time budget was used up.
    NotRun,
}

const OUTCOMES: [(Outcome, &str); 6] = [
    (Outcome::Passed, "passed"),
    (Outcome::Same, "same"),
    (Outcome::Other, "other"),
    (Outcome::Error, "error"),
    (Outcome::NotSerial, "not-serial"),
    (Outcome::NotRun, "not-run"),
];

impl Outcome {
    pub fn word(self) -> &'static str {
        OUTCOMES.iter().find(|o| o.0 == self).map_or("", |o| o.1)
    }
    fn of_word(w: &str) -> Option<Outcome> {
        OUTCOMES.iter().find(|o| o.1 == w).map(|o| o.0)
    }
}

/// The outcome of a contrast's verdict against the failing run's.
pub fn outcome_of(
    failing: &What,
    kind: &str,
    verdict: &str,
    findings: &[hydo_results::Finding],
) -> Outcome {
    if kind == "ok" {
        return Outcome::Passed;
    }
    let w = hydo_explore::advice::what_of(verdict, findings);
    // the same check, and what it found starts with the same words (PhotoPrism's check of
    // album pairs fails after a clock step with `404 Album not found`, and without one with
    // edits lost in a race: another failure of the same check)
    let alike = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => found_key(a) == found_key(b),
        _ => true,
    };
    match (failing, &w) {
        (
            What::Check {
                id: Some(a),
                found: fa,
                ..
            },
            What::Check {
                id: Some(b),
                found: fb,
                ..
            },
        ) if a == b && alike(fa, fb) => Outcome::Same,
        (
            What::Check {
                id: None,
                found: fa,
                ..
            },
            What::Check {
                id: None,
                found: fb,
                ..
            },
        ) if alike(fa, fb) => Outcome::Same,
        (What::NoRestart { service: a }, What::NoRestart { service: b }) if a == b => Outcome::Same,
        (_, What::Error { .. }) => Outcome::Error,
        _ => Outcome::Other,
    }
}

/// The first words of what a check found, with each run of digits as `#`: two findings of
/// the same kind (`m5 was acknowledged to process 5 ...`, `m10 was acknowledged to process 10
/// ...`) give the same key.
pub fn found_key(found: &str) -> String {
    let mut out = String::new();
    let mut digit = false;
    for c in found.chars() {
        if c.is_ascii_digit() {
            if !digit {
                out.push('#');
            }
            digit = true;
        } else {
            digit = false;
            out.push(c);
        }
    }
    out.split_whitespace().take(5).collect::<Vec<_>>().join(" ")
}

/// One contrast that hydo ran (or did not run).
#[derive(Clone, Debug, PartialEq)]
pub struct Contrast {
    pub role: Role,
    pub schedule: String,
    pub value: Option<i64>,
    pub outcome: Outcome,
    /// The verdict's words.
    pub verdict: String,
    pub fp: Option<String>,
    /// Its run directory, relative to the failing run's.
    pub dir: Option<String>,
    /// How long it ran (seconds of the host).
    pub secs: f64,
    /// Its first fault's guest time minus the failing run's (a moved fault), when both runs
    /// recorded it.
    pub shift_s: Option<f64>,
}

/// The contrasts of one failure.
#[derive(Clone, Debug, PartialEq)]
pub struct Contrasts {
    pub kind: Kind,
    /// The failing schedule.
    pub schedule: String,
    pub service: Option<String>,
    pub value: Option<i64>,
    pub netem: Option<String>,
    /// How many ran side by side.
    pub at_once: usize,
    /// The time budget (seconds) and how long they took together.
    pub budget_s: u64,
    pub secs: f64,
    pub items: Vec<Contrast>,
}

impl Contrasts {
    pub fn to_json(&self) -> Value {
        json!({
            "v": 1,
            "kind": self.kind.word(),
            "schedule": self.schedule,
            "service": self.service,
            "value": self.value,
            "netem": self.netem,
            "at_once": self.at_once,
            "budget_s": self.budget_s,
            "secs": (self.secs * 10.0).round() / 10.0,
            "items": self.items.iter().map(|c| json!({
                "role": c.role.word(),
                "schedule": c.schedule,
                "value": c.value,
                "outcome": c.outcome.word(),
                "verdict": c.verdict,
                "fp": c.fp,
                "dir": c.dir,
                "secs": (c.secs * 10.0).round() / 10.0,
                "shift_s": c.shift_s.map(|s| (s * 10.0).round() / 10.0),
            })).collect::<Vec<_>>(),
        })
    }

    pub fn of_json(v: &Value) -> Option<Contrasts> {
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let mut items = Vec::new();
        for c in v.get("items")?.as_array()? {
            items.push(Contrast {
                role: Role::of_word(c.get("role")?.as_str()?)?,
                schedule: s(c, "schedule")?,
                value: c.get("value").and_then(Value::as_i64),
                outcome: Outcome::of_word(c.get("outcome")?.as_str()?)?,
                verdict: s(c, "verdict").unwrap_or_default(),
                fp: s(c, "fp"),
                dir: s(c, "dir"),
                secs: c.get("secs").and_then(Value::as_f64).unwrap_or(0.0),
                shift_s: c.get("shift_s").and_then(Value::as_f64),
            });
        }
        Some(Contrasts {
            kind: Kind::of_word(v.get("kind")?.as_str()?)?,
            schedule: s(v, "schedule")?,
            service: s(v, "service"),
            value: v.get("value").and_then(Value::as_i64),
            netem: s(v, "netem"),
            at_once: v.get("at_once").and_then(Value::as_u64).unwrap_or(1) as usize,
            budget_s: v
                .get("budget_s")
                .and_then(Value::as_u64)
                .unwrap_or(BUDGET_S),
            secs: v.get("secs").and_then(Value::as_f64).unwrap_or(0.0),
            items,
        })
    }

    /// The contrasts kept in `dir` (a run directory, or an exploration's problem folder).
    pub fn read(dir: &Path) -> Option<Contrasts> {
        let t = std::fs::read_to_string(dir.join(FILE)).ok()?;
        Contrasts::of_json(&serde_json::from_str(&t).ok()?)
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let t = serde_json::to_string_pretty(&self.to_json()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(FILE), t + "\n")
            .map_err(|e| format!("{}: {e}", dir.join(FILE).display()))
    }
}

// ------------------------------------------------------------------ sentences

/// What the account needs to say the contrasts in words.
pub struct Say<'a> {
    /// The system's name for a sentence (`Zipline`).
    pub sys: &'a str,
    /// The broken promise names lost items (`r0-0` ...): their count; 0 for a broken rule.
    pub lost: usize,
    /// The failure is a service that did not start again.
    pub no_restart: bool,
}

/// The contrasts in words: the sentences that say what they show (at most two), a sentence of
/// where it fails (the moved faults and the smaller steps), and whether the contrasts measured
/// the opposite of the template's guess about the cause, which the account then leaves out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub cause: Vec<String>,
    pub window: Option<String>,
    pub replaces_guess: bool,
}

fn passes(say: &Say) -> String {
    if say.no_restart {
        "starts every service again".into()
    } else if say.lost > 0 {
        "loses nothing".into()
    } else {
        "passes your check".into()
    }
}

fn same(say: &Say) -> String {
    if say.no_restart {
        "fails the same way".into()
    } else if say.lost == 1 {
        "loses it too".into()
    } else if say.lost > 1 {
        "loses them too".into()
    } else {
        "fails the same way".into()
    }
}

/// The outcome of a contrast that lost other items than the failing run (a moved fault, a kill in
/// place of a pause): "loses confirmed data too", not "loses them too" (a reader of Milestone
/// 570: an earlier power cut cannot lose writes confirmed after it).
fn moved_words_of(say: &Say, o: Outcome) -> Option<String> {
    match o {
        Outcome::Same if say.lost > 0 && !say.no_restart => Some("loses confirmed data too".into()),
        _ => outcome_words(say, o),
    }
}

fn outcome_words(say: &Say, o: Outcome) -> Option<String> {
    match o {
        Outcome::Passed => Some(passes(say)),
        Outcome::Same => Some(same(say)),
        _ => None,
    }
}

fn svc_words(s: &str) -> String {
    let names: Vec<String> = s.split(',').map(|x| format!("`{x}`")).collect();
    hydo_schedule::describe::and_list(&names)
}

fn secs_words(s: f64) -> String {
    let a = s.abs();
    if a < 1.0 {
        format!("{:.1} s", a)
    } else {
        format!("{} s", a.round() as i64)
    }
}

/// `a power cut 6 s earlier` / `2 steps later`.
fn moved_words(noun: &str, c: &Contrast, at: Option<i64>) -> String {
    let later = match (c.value, at) {
        (Some(v), Some(a)) => v > a,
        _ => c.role == Role::Later,
    };
    let by = match c.shift_s {
        Some(s) if s.abs() >= 0.1 => secs_words(s),
        _ => match (c.value, at) {
            (Some(v), Some(a)) => format!(
                "{} {}",
                (v - a).abs(),
                if (v - a).abs() == 1 {
                    "workload step"
                } else {
                    "workload steps"
                }
            ),
            _ => format!("{MOVE} workload steps"),
        },
    };
    format!("{noun} {by} {}", if later { "later" } else { "earlier" })
}

fn sentence_start(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn clock_words(delta: i64) -> String {
    format!(
        "a step {} of {} s",
        if delta < 0 { "back" } else { "forward" },
        delta.abs()
    )
}

/// The contrasts' sentences.
pub fn words(c: &Contrasts, say: &Say) -> Words {
    let mut w = Words::default();
    let get = |r: Role| c.items.iter().find(|x| x.role == r);
    let svc = c.service.as_deref().map(svc_words);
    let sys = say.sys;
    let it = if say.lost > 1 { "them" } else { "it" };
    match c.kind {
        Kind::Cut => {
            if let Some(k) = get(Role::KillAtCut) {
                let who = match &c.service {
                    Some(s) => svc_words(s),
                    None => "every service".into(),
                };
                w.replaces_guess = matches!(k.outcome, Outcome::Passed | Outcome::Same);
                match k.outcome {
                    Outcome::Passed => w.cause.push(format!(
                        "A kill of {who} at the same step {}, so what the power cut took was \
                         still in memory and not yet on the disk. {sys} does not sync {it} (fsync){}.",
                        passes(say),
                        if say.no_restart { "" } else { " before it answers" }
                    )),
                    Outcome::Same => {
                        w.replaces_guess = true;
                        w.cause.push(format!(
                            "A kill of {who} at the same step {} too, so it is not the disk. {sys} \
                             loses {it} when its processes stop.",
                            same(say).trim_end_matches(" too")
                        ));
                    }
                    _ => {}
                }
            }
            w.window = window(c, say, "A power cut", "one");
        }
        Kind::Kill => {
            let who = svc.clone().unwrap_or_else(|| "the service".into());
            if let Some(g) = get(Role::Graceful) {
                w.replaces_guess = matches!(g.outcome, Outcome::Passed | Outcome::Same);
                match g.outcome {
                    Outcome::Passed => w.cause.push(format!(
                        "A graceful stop of {who} (SIGTERM) at the same step {}, so {who} keeps \
                         {it} in memory and writes {it} to the disk only when it stops: a crash \
                         loses {it}. {sys} confirmed {it} before {} kept for good.",
                        passes(say),
                        if it == "them" { "they were" } else { "it was" }
                    )),
                    Outcome::Same => w.cause.push(format!(
                        "A graceful stop of {who} (SIGTERM) at the same step {}, so {who} does \
                         not keep {it} even when it has time to stop.",
                        same(say)
                    )),
                    _ => {}
                }
            }
            w.window = window(c, say, &format!("A kill of {who}"), "one");
        }
        Kind::Pause => {
            let who = svc.clone().unwrap_or_else(|| "the service".into());
            if let Some(k) = get(Role::KillAtPause) {
                match k.outcome {
                    Outcome::Passed => w.cause.push(format!(
                        "With {who} killed at the same step instead of paused, it {}. {sys} \
                         copes with {who} refusing connections, but not with {who} that \
                         hangs.",
                        passes(say)
                    )),
                    Outcome::Same => w.cause.push(format!(
                        "With {who} killed at the same step instead of paused, it {}. {sys} \
                         also loses the work when {who} is down.",
                        moved_words_of(say, Outcome::Same).unwrap_or_default()
                    )),
                    _ => {}
                }
            }
            let mut parts: Vec<String> = Vec::new();
            if let Some(o) = get(Role::Shorter).and_then(|x| moved_words_of(say, x.outcome)) {
                parts.push(format!("a pause of one step {o}"));
            }
            if let Some(l) = get(Role::Later) {
                if let Some(o) = moved_words_of(say, l.outcome) {
                    let noun = "the same pause";
                    parts.push(format!("{} {o}", moved_words(noun, l, c.value)));
                }
            }
            if !parts.is_empty() {
                w.window = Some(sentence_start(&format!("{}.", join_semi(&parts))));
            }
        }
        Kind::Clock => {
            let delta = c.value.unwrap_or(0);
            if let Some(o) = get(Role::OtherWay) {
                match o.outcome {
                    Outcome::Passed => w.cause.push(format!(
                        "{} {}, so it is the clock going {} that breaks it.",
                        sentence_start(&clock_words(-delta)),
                        passes(say),
                        if delta < 0 { "back" } else { "forward" }
                    )),
                    Outcome::Same => w.cause.push(format!(
                        "{} {}, so a jump of the clock either way breaks it.",
                        sentence_start(&clock_words(-delta)),
                        same(say)
                    )),
                    _ => {}
                }
            }
            let mut parts: Vec<String> = Vec::new();
            for r in [Role::SmallerStep, Role::SmallestStep] {
                if let Some(x) = get(r) {
                    if let (Some(v), Some(o)) = (x.value, outcome_words(say, x.outcome)) {
                        parts.push(format!("{} {o}", clock_words(v)));
                    }
                }
            }
            if !parts.is_empty() {
                w.window = Some(sentence_start(&format!("{}.", join_semi(&parts))));
            }
        }
        Kind::Network => {
            let mut parts: Vec<String> = Vec::new();
            let both = |o: Outcome| {
                get(Role::OneWayReq).is_some_and(|x| x.outcome == o)
                    && get(Role::OneWayResp).is_some_and(|x| x.outcome == o)
            };
            if both(Outcome::Same) {
                parts.push(format!(
                    "with the fault on either direction alone it {}",
                    same(say)
                ));
            } else if both(Outcome::Passed) {
                parts.push(format!(
                    "with the fault on either direction alone it {}, so it needs both lost \
                     requests and lost answers",
                    passes(say)
                ));
            }
            let merged = !parts.is_empty();
            for r in [Role::OneWayReq, Role::OneWayResp] {
                if merged {
                    break;
                }
                if let Some(x) = get(r) {
                    if let Some(o) = outcome_words(say, x.outcome) {
                        parts.push(format!(
                            "with the fault only on {} it {o}",
                            direction_words(c.service.as_deref().unwrap_or(""), r)
                        ));
                    }
                }
            }
            if !parts.is_empty() {
                let mut s = sentence_start(&format!("{}.", join_semi(&parts)));
                let req = get(Role::OneWayReq).map(|x| x.outcome);
                let resp = get(Role::OneWayResp).map(|x| x.outcome);
                // a service's port: `req` is the packets to it, `resp` its answers (a link's
                // directions carry both requests and answers)
                let port = c
                    .service
                    .as_deref()
                    .is_some_and(|t| !t.contains('-') && !t.contains('/') && !t.contains('.'));
                match (port, req, resp) {
                    (true, Some(Outcome::Passed), Some(Outcome::Same)) => {
                        s.push_str(" So the requests arrived and only their answers were lost.")
                    }
                    (true, Some(Outcome::Same), Some(Outcome::Passed)) => s.push_str(
                        " So the lost packets on the way there break it, not lost answers.",
                    ),
                    _ => {}
                }
                w.cause.push(s);
            }
            if let Some(x) = get(Role::Shorter) {
                if let Some(o) = outcome_words(say, x.outcome) {
                    w.window = Some(format!("The same network fault for one step {o}."));
                }
            }
        }
        Kind::Race => {
            if let Some(x) = get(Role::Serial) {
                w.replaces_guess = matches!(x.outcome, Outcome::Passed | Outcome::Same);
                match x.outcome {
                    Outcome::Passed => w.cause.push(format!(
                        "The same commands run one at a time {}, so this is a race: each \
                         request checked the rule before the others had saved their changes. \
                         A lock or a database constraint over the check and the write makes it \
                         hold.",
                        if say.lost > 0 {
                            "lose nothing".to_string()
                        } else {
                            "pass your check".to_string()
                        }
                    )),
                    Outcome::Same => {
                        w.replaces_guess = true;
                        w.cause.push(format!(
                            "The same commands run one at a time fail the same way, so this is \
                             not a race. {sys} breaks the rule with one request at a time."
                        ));
                    }
                    _ => {}
                }
            }
            if let Some(x) = get(Role::WithoutFault) {
                let fault = match c.netem.as_deref() {
                    Some(n)
                        if n.split(',')
                            .step_by(2)
                            .all(|k| k == "delay" || k == "reorder") =>
                    {
                        "the network delay"
                    }
                    _ => "the network fault",
                };
                match x.outcome {
                    Outcome::Passed => {
                        w.window = Some(format!(
                        "Without {fault} it {}: the race needs the requests to overlap that long.",
                        passes(say)
                    ))
                    }
                    Outcome::Same => {
                        w.window = Some(format!(
                            "Without {fault} it {} too: the race needs no fault.",
                            same(say).trim_end_matches(" too")
                        ))
                    }
                    _ => {}
                }
            }
        }
    }
    // every contrast failed another way, and alike: the check also breaks for a reason that the
    // fault does not cause, which hides what the contrasts would show
    let ran: Vec<&Contrast> = c
        .items
        .iter()
        .filter(|x| !matches!(x.outcome, Outcome::NotRun | Outcome::Error))
        .collect();
    if ran.len() >= 2 && ran.iter().all(|x| x.outcome == Outcome::Other) {
        let found: Vec<String> = ran
            .iter()
            .filter_map(|x| match hydo_explore::advice::what_of(&x.verdict, &[]) {
                What::Check { found: Some(f), .. } => Some(f),
                _ => None,
            })
            .collect();
        if found.len() == ran.len() && found.iter().all(|f| found_key(f) == found_key(&found[0])) {
            let f = found[0].trim().trim_end_matches('.');
            let f: String = f.chars().take(160).collect();
            w.cause.push(format!(
                "Each change hydo tried made your check fail another way (`{f}`), so the check \
                 also breaks for a reason that this fault does not cause."
            ));
        }
    }
    w
}

/// The words of a one-way network fault's direction (hydo-control's `O=`: `req` is the packets
/// to a service's port, or from the first service of a link to the others; `resp` the other way).
fn direction_words(target: &str, r: Role) -> String {
    let req = r == Role::OneWayReq;
    if let Some(a) = target.strip_suffix("-*") {
        return if req {
            format!("the packets that `{a}` sends")
        } else {
            format!("the packets that `{a}` receives")
        };
    }
    if let Some((a, b)) = target.split_once('-') {
        return if req {
            format!("the packets from `{a}` to `{b}`")
        } else {
            format!("the packets from `{b}` to `{a}`")
        };
    }
    if req {
        format!("the packets to `{target}`")
    } else {
        format!("the answers of `{target}`")
    }
}

fn join_semi(parts: &[String]) -> String {
    match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        _ => format!(
            "{}, and {}",
            parts[..parts.len() - 1].join(", "),
            parts[parts.len() - 1]
        ),
    }
}

/// The sentence of the moved faults: `A power cut 6 s earlier passes your check, and one 5 s
/// later loses them too.`
fn window(c: &Contrasts, say: &Say, noun: &str, again: &str) -> Option<String> {
    // both moves ended alike and neither has a time: one phrase (`2 workload steps earlier or
    // later loses them too`)
    let get = |r: Role| c.items.iter().find(|x| x.role == r);
    if let (Some(e), Some(l)) = (get(Role::Earlier), get(Role::Later)) {
        if let (Some(o), None, None) = (
            moved_words_of(say, e.outcome).filter(|_| e.outcome == l.outcome),
            e.shift_s,
            l.shift_s,
        ) {
            let n = match (e.value, l.value, c.value) {
                (Some(a), Some(b), Some(at)) if at - a == b - at => at - a,
                _ => MOVE as i64,
            };
            return Some(format!(
                "{noun} {n} workload {} earlier or later {o}.",
                if n == 1 { "step" } else { "steps" }
            ));
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for r in [Role::Earlier, Role::Later] {
        let Some(x) = c.items.iter().find(|x| x.role == r) else {
            continue;
        };
        let Some(o) = moved_words_of(say, x.outcome) else {
            continue;
        };
        let n = if parts.is_empty() {
            noun.to_string()
        } else {
            again.to_string()
        };
        parts.push(format!("{} {o}", moved_words(&n, x, c.value)));
    }
    (!parts.is_empty()).then(|| format!("{}.", join_semi(&parts)))
}

/// What a contrast changed, in words (`a kill of every service in place of the power cut`).
fn change_words(c: &Contrasts, x: &Contrast) -> String {
    let svc = c.service.as_deref().map(svc_words);
    let who = svc.clone().unwrap_or_else(|| "the service".into());
    let fault = match c.kind {
        Kind::Cut => "the power cut".to_string(),
        Kind::Kill => format!("the kill of {who}"),
        Kind::Pause => format!("the pause of {who}"),
        Kind::Clock => "the clock step".to_string(),
        Kind::Network | Kind::Race => "the network fault".to_string(),
    };
    let steps = |v: Option<i64>| {
        let n = match (v, c.value) {
            (Some(v), Some(a)) => (v - a).abs(),
            _ => MOVE as i64,
        };
        format!("{n} workload {}", if n == 1 { "step" } else { "steps" })
    };
    match x.role {
        Role::KillAtCut => format!(
            "a kill of {} in place of the power cut",
            svc.unwrap_or_else(|| "every service".into())
        ),
        Role::Graceful => format!("a graceful stop (SIGTERM) in place of {fault}"),
        Role::KillAtPause => format!("a kill of {who} in place of the pause"),
        Role::Earlier => format!("{fault} {} earlier", steps(x.value)),
        Role::Later => format!("{fault} {} later", steps(x.value)),
        Role::Shorter => format!("{fault} for one workload step"),
        Role::SmallerStep | Role::SmallestStep | Role::OtherWay => {
            clock_words(x.value.unwrap_or(0))
        }
        Role::OneWayReq | Role::OneWayResp => format!(
            "the fault on {} only",
            direction_words(c.service.as_deref().unwrap_or(""), x.role)
        ),
        Role::Serial => "the same commands one at a time".into(),
        Role::WithoutFault => "the same run without the network fault".into(),
    }
}

/// The contrasts as lines for the account: what each changed and how it ended
/// (`A graceful stop (SIGTERM) in place of the kill of redis: passes`), and the command that
/// runs it.
pub fn listed(c: &Contrasts, command: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    c.items
        .iter()
        .map(|x| {
            let o = match x.outcome {
                Outcome::Passed => "passes",
                Outcome::Same => "fails the same way",
                Outcome::Other => "fails another way",
                Outcome::Error => "ended without a verdict",
                Outcome::NotSerial => "its requests still ran at once",
                Outcome::NotRun => "not run (time budget)",
            };
            (
                format!("{}: {o}.", sentence_start(&change_words(c, x))),
                command(&x.schedule),
            )
        })
        .collect()
}

// ------------------------------------------------------------------ running them

/// Where and how the contrasts of one failure run.
pub struct Job<'a> {
    pub image: &'a Path,
    pub image_sha: Option<String>,
    pub opts: &'a crate::runs::RunOpts,
    /// The failing run's directory: the contrasts go into its `contrast/` folder, unless `out`.
    pub base: PathBuf,
    pub failing: &'a hydo_results::Run,
    pub what: What,
    /// The failing run's first fault, in seconds of the guest.
    pub fault_s: Option<f64>,
    pub budget_s: u64,
    pub at_once: usize,
}

/// Run a plan's variations, at most `job.at_once` side by side, none started after the budget;
/// the contrasts are written to `<base>/contrasts.json`.
pub fn run_all(ctx: &crate::ctx::Ctx, plan: &Plan, job: &Job) -> Contrasts {
    let t0 = Instant::now();
    let folder = job.base.join(DIR);
    let jobs: Vec<(usize, Variant)> = plan.variants.iter().cloned().enumerate().collect();
    let results = crate::delegated::side_by_side(jobs, job.at_once, |(k, v)| {
        if t0.elapsed().as_secs() >= job.budget_s {
            return Contrast {
                role: v.role,
                schedule: v.schedule.clone(),
                value: v.value,
                outcome: Outcome::NotRun,
                verdict: String::new(),
                fp: None,
                dir: None,
                secs: 0.0,
                shift_s: None,
            };
        }
        let name = format!("{}-{}", k + 1, v.role.word());
        let out = folder.join(&name);
        let _ = std::fs::create_dir_all(&out);
        let t = Instant::now();
        let r = crate::runs::try_run_to_dir_silent(
            ctx,
            job.image,
            job.image_sha.clone(),
            &v.schedule,
            &out,
            job.opts,
        );
        let secs = t.elapsed().as_secs_f64();
        let rel = format!("{DIR}/{name}");
        match r {
            Ok(Some(run)) => {
                let mut o = outcome_of(
                    &job.what,
                    &run.verdict.kind,
                    &run.verdict.text,
                    &run.findings,
                );
                let facts = crate::htmlreport::account::run_facts(&out, &run);
                if v.role == Role::Serial && facts.concurrent && o != Outcome::Error {
                    o = Outcome::NotSerial;
                }
                let shift_s = match (facts.fault_s, job.fault_s) {
                    (Some(a), Some(b)) if matches!(v.role, Role::Earlier | Role::Later) => {
                        Some(a - b)
                    }
                    _ => None,
                };
                Contrast {
                    role: v.role,
                    schedule: v.schedule.clone(),
                    value: v.value,
                    outcome: o,
                    verdict: run.verdict.text.clone(),
                    fp: Some(run.fingerprints.fp.clone()).filter(|f| !f.is_empty()),
                    dir: Some(rel),
                    secs,
                    shift_s,
                }
            }
            Ok(None) => Contrast {
                role: v.role,
                schedule: v.schedule.clone(),
                value: v.value,
                outcome: Outcome::Error,
                verdict: format!("no result (engine.log in {})", out.display()),
                fp: None,
                dir: Some(rel),
                secs,
                shift_s: None,
            },
            Err(why) => Contrast {
                role: v.role,
                schedule: v.schedule.clone(),
                value: v.value,
                outcome: Outcome::Error,
                verdict: format!("not run: {why}"),
                fp: None,
                dir: None,
                secs,
                shift_s: None,
            },
        }
    });
    let c = Contrasts {
        kind: plan.kind,
        schedule: job.failing.schedule.clone(),
        service: plan.service.clone(),
        value: plan.value,
        netem: plan.netem.clone(),
        at_once: job.at_once,
        budget_s: job.budget_s,
        secs: t0.elapsed().as_secs_f64(),
        items: results,
    };
    if let Err(e) = c.write(&job.base) {
        eprintln!("hydo: the contrasts were not written: {e}");
    }
    c
}

/// How many runs from fresh boots of this guest go side by side here: one on the Mac (one VM
/// at a time), else as many as the free hardware threads and the memory hold (Milestone 504's
/// rule for an exploration's replays).
pub fn at_once_here(
    ctx: &crate::ctx::Ctx,
    run: &hydo_results::Run,
    image: &Path,
    n: usize,
) -> usize {
    if ctx.platform != crate::ctx::Platform::Linux || n < 2 {
        return 1;
    }
    let e = run.engine.as_ref();
    let ram = e.and_then(|e| e.ram_mib).unwrap_or(1024);
    let img = std::fs::metadata(image).map_or(0, |m| m.len() >> 20);
    let per_run = match e.and_then(|e| e.backend.as_deref()) {
        Some("hvx") => ram + img + 256,
        _ => ram + 256,
    };
    hydo_explore::pool::side_by_side(
        n,
        hydo_explore::run::free_threads(),
        hydo_engine::available_mib(),
        per_run,
    )
}

/// `--contrast` and `--contrast-budget SECS` taken out of a command's options: None without
/// `--contrast`, else the budget in seconds.
pub fn take_flags(args: &mut Vec<String>) -> Result<Option<u64>, String> {
    let on = args.iter().any(|a| a == "--contrast");
    args.retain(|a| a != "--contrast");
    let mut budget = BUDGET_S;
    if let Some(i) = args.iter().position(|a| a == "--contrast-budget") {
        let v = args
            .get(i + 1)
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or("--contrast-budget takes a number of seconds")?;
        args.drain(i..i + 2);
        if !on {
            return Err("--contrast-budget goes with --contrast".into());
        }
        budget = v;
    }
    Ok(on.then_some(budget))
}

/// The folder of an exploration with one folder per problem's contrasts (`contrasts/<tag>/`).
pub const EXPLORE_DIR: &str = "contrasts";

fn facts_of(
    dir: &Path,
    run: &hydo_results::Run,
    files: &crate::inspect::drive::RunFiles,
    pr: &crate::htmlreport::story::Project,
    image: &str,
) -> (Facts, Option<f64>) {
    let rf = crate::htmlreport::account::run_facts_with(dir, run, files, Some(pr));
    (
        Facts {
            services: crate::htmlreport::story::services(dir, Some(image)),
            concurrent: rf.concurrent,
            sends_at_once: rf.sends_at_once,
            compose: rf.compose,
        },
        rf.fault_s,
    )
}

/// `hydo run --contrast`: the contrasts of the failed run in `dir`, into `dir/contrast/` and
/// `dir/contrasts.json`. None for a failure without contrasts (an error before the checks, a
/// failing disk, a schedule hydo cannot vary).
pub fn for_run(
    ctx: &crate::ctx::Ctx,
    image: &Path,
    opts: &crate::runs::RunOpts,
    dir: &Path,
    run: &hydo_results::Run,
    budget_s: u64,
) -> Option<Contrasts> {
    let img = image.display().to_string();
    let pr = crate::htmlreport::story::project(dir, Some(&img), &[]);
    let what = crate::htmlreport::story::what_of(run, &pr);
    if !matches!(what, What::Check { .. } | What::NoRestart { .. }) {
        return None;
    }
    let (facts, fault_s) = facts_of(dir, run, &Default::default(), &pr, &img);
    let Some(plan) = plan(&run.schedule, &facts) else {
        println!(
            "hydo: no contrast runs: {} (hydo guide inspect, \"Contrast runs\")",
            if facts.sends_at_once
                && Schedule::parse(&run.schedule)
                    .ok()
                    .and_then(|s| kind_of(&s, &facts))
                    .is_some_and(|k| k.0 == Kind::Race)
            {
                "a test command sends its requests at once by itself, so hydo cannot run them \
                 one at a time"
            } else {
                "hydo has none for this type of failure"
            }
        );
        return None;
    };
    let at_once = at_once_here(ctx, run, image, plan.variants.len());
    println!(
        "hydo: {} contrast {} of the failing schedule, {at_once} side by side (at most {budget_s} s)",
        plan.variants.len(),
        if plan.variants.len() == 1 { "run" } else { "runs" },
    );
    let c = run_all(
        ctx,
        &plan,
        &Job {
            image,
            image_sha: run.image.as_ref().and_then(|i| i.sha256.clone()),
            opts,
            base: dir.to_path_buf(),
            failing: run,
            what,
            fault_s,
            budget_s,
            at_once,
        },
    );
    println!("{}", summary_line(&c, &dir.join(DIR).display().to_string()));
    Some(c)
}

/// `hydo explore --contrast`: the contrasts of each problem's minimal run, the first problems
/// first, until the budget is used up; each problem's into `<dir>/contrasts/<tag>/`.
pub fn for_exploration(ctx: &crate::ctx::Ctx, dir: &Path, budget_s: u64) {
    let Ok(hydo_results::Results::Exploration {
        doc: Some(doc),
        events,
        ..
    }) = hydo_results::read_dir(dir)
    else {
        return;
    };
    let shown = dir.display().to_string();
    let story = crate::htmlreport::exploration_story(dir, &doc, events.as_ref(), &shown);
    let pr = crate::htmlreport::story::project(dir, Some(&doc.image.path), &[]);
    let image = Path::new(&doc.image.path);
    let mut opts = crate::runs::RunOpts::of_eargs(doc.engine.args.as_deref().unwrap_or(&[]));
    if opts.vcpus.is_none() {
        opts.vcpus = doc.engine.vcpus.filter(|n| *n > 1).map(|n| n as u32);
    }
    let t0 = Instant::now();
    for it in story.items.iter().filter(|i| i.account.is_some()) {
        let Some(tag) = it.tag.as_deref() else {
            continue;
        };
        let Some(run) = story.by_tag.get(tag) else {
            continue;
        };
        let left = budget_s.saturating_sub(t0.elapsed().as_secs());
        if left == 0 {
            eprintln!("hydo explore: the contrasts' time budget ({budget_s} s) is used up");
            break;
        }
        let files = crate::inspect::drive::RunFiles::explorer(tag);
        let (facts, fault_s) = facts_of(dir, run, &files, &pr, &doc.image.path);
        let Some(plan) = plan(&run.schedule, &facts) else {
            continue;
        };
        let base = dir.join(EXPLORE_DIR).join(tag);
        let _ = std::fs::create_dir_all(&base);
        let mut run_e = (*run).clone();
        if run_e.engine.is_none() {
            run_e.engine = Some(doc.engine.clone());
        }
        let at_once = at_once_here(ctx, &run_e, image, plan.variants.len());
        eprintln!(
            "hydo explore: {} contrast runs of {}'s minimal schedule, {at_once} side by side",
            plan.variants.len(),
            it.link
        );
        let c = run_all(
            ctx,
            &plan,
            &Job {
                image,
                image_sha: doc.image.sha256.clone(),
                opts: &opts,
                base: base.clone(),
                failing: run,
                what: crate::htmlreport::story::what_of(run, &pr),
                fault_s,
                budget_s: left,
                at_once,
            },
        );
        eprintln!(
            "{}",
            summary_line(&c, &base.join(DIR).display().to_string())
        );
    }
}

/// The contrasts' line for a terminal, after they ran (`folder`: where their run directories are).
pub fn summary_line(c: &Contrasts, folder: &str) -> String {
    let n = c
        .items
        .iter()
        .filter(|x| x.outcome != Outcome::NotRun)
        .count();
    format!(
        "hydo: {n} contrast {} in {:.0} s, {} side by side ({folder})",
        if n == 1 { "run" } else { "runs" },
        c.secs,
        c.at_once,
    )
}

#[cfg(test)]
mod tests;
