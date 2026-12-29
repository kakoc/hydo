//! The explorer's working form of a schedule: explore.py's schedule dict as a struct. Generators,
//! the shrinker and the fault-space filters change it; `Ex::render` prints it as the schedule
//! string and `Ex::parse` reads one back (both in gen.rs, because they depend on the fault space).
//!
//! The field values keep explore.py's types where the output depends on them: a knob value is a
//! number or a text (`M=2` parses as the number 2), a protocol-fault rule value is absent, a number
//! or a text (`delay=0300` parses as 300), a pause is counted (`+n`) or timed (`~off:dur`).

use std::fmt;

/// A knob value (`M=`, `R=`, a manifest knob): explore.py keeps `M` as an int when it is digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KV {
    Int(i64),
    Str(String),
}

impl fmt::Display for KV {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KV::Int(i) => write!(f, "{i}"),
            KV::Str(s) => f.write_str(s),
        }
    }
}

/// `P=`: paused for n orders (`svc@at+n`) or, timed, `off` ms after order `at` for `dur` ms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pause {
    Plus(String, i64, i64),
    Timed(String, i64, i64, i64),
}

impl Pause {
    pub fn svc(&self) -> &str {
        match self {
            Pause::Plus(s, ..) | Pause::Timed(s, ..) => s,
        }
    }
}

/// Tick jitter: seeded (`tj= tjpm= tjmax= [tjlo= tjhi=]`) or an explicit list (`tjx=`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tj {
    Seed {
        seed: u64,
        pm: i64,
        max: i64,
        lo: i64,
        hi: i64,
    },
    X(Vec<(i64, i64)>),
}

/// A protocol-fault rule value: none (`drop`), a number (`status=503`) or a text (`effect=yes`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RV {
    None,
    Int(i64),
    Str(String),
}

impl RV {
    pub fn int(&self) -> Option<i64> {
        match self {
            RV::Int(i) => Some(*i),
            _ => None,
        }
    }
}

pub type Rule = (String, RV);

/// One `H=<target>@<from>-<to>:<rules>` token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct H {
    pub target: String,
    pub a: i64,
    pub b: i64,
    pub rules: Vec<Rule>,
}

/// `F=<svc><dir><peer>@<step>#<n>[:<match>]:<dur>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fc {
    pub svc: String,
    pub dir: char,
    pub peer: String,
    pub step: i64,
    pub n: i64,
    pub matched: Option<String>,
    pub dur: i64,
}

pub type Kinds = Vec<(String, i64)>;

/// `A=<event>[#<nth>][@<at>][+<delay>]:<action>` (M139): a reaction to the guest's first
/// assertion record of `event` after step `at` (the nth with `#<nth>`, Milestone 345); `action`
/// is `cut`, `kill-<svc>`, `kill-now-<svc>` (Milestone 305), `stop-<svc>-<ms>` or `cont-<svc>`
/// (hydo_schedule::React).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ra {
    pub event: String,
    /// Which record of the event acts, from 1 (Milestone 345).
    pub nth: i64,
    pub at: i64,
    pub delay: i64,
    pub action: String,
}

impl Ra {
    /// The action's kind: `cut`, `kill`, `stop` or `cont`.
    pub fn kind(&self) -> &str {
        self.action.split('-').next().unwrap_or("")
    }

    /// The service the action acts on (none for a cut).
    pub fn svc(&self) -> Option<&str> {
        // Milestone 305: `kill-now-<svc>`
        if let Some(s) = self.action.strip_prefix("kill-now-") {
            return Some(s);
        }
        // Milestone 355: `powerloss-<svc>`
        if let Some(s) = self.action.strip_prefix("powerloss-") {
            return Some(s);
        }
        let mut it = self.action.split('-');
        it.next();
        it.next()
    }
}

/// The text of one `A=` token.
pub fn render_a(a: &Ra) -> String {
    let mut t = format!("A={}", a.event);
    if a.nth > 1 {
        t.push_str(&format!("#{}", a.nth));
    }
    if a.at > 0 {
        t.push_str(&format!("@{}", a.at));
    }
    if a.delay > 0 {
        t.push_str(&format!("+{}", a.delay));
    }
    t.push(':');
    t.push_str(&a.action);
    t
}

/// One `A=` token's value (after `A=`); Err for a malformed one.
pub fn parse_a(v: &str) -> Result<Ra, String> {
    let (head, action) = v
        .split_once(':')
        .ok_or_else(|| format!("bad A= token {v}"))?;
    let num = |x: &str| {
        x.parse::<i64>()
            .map_err(|_| format!("bad A= token {v}: {x:?} is not a number"))
    };
    let (head, delay) = match head.rsplit_once('+') {
        Some((h, d)) => (h, num(d)?),
        None => (head, 0),
    };
    let (event, at) = match head.split_once('@') {
        Some((e, a)) => (e, num(a)?),
        None => (head, 0),
    };
    let (event, nth) = match event.split_once('#') {
        Some((e, k)) => (e, num(k)?),
        None => (event, 1),
    };
    Ok(Ra {
        event: event.to_string(),
        nth,
        at,
        delay,
        action: action.to_string(),
    })
}

/// explore.py's schedule dict. `None` / empty = the key is absent.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct S {
    pub disk: String,
    pub dseed: u64,
    /// K=svc@at+down
    pub k: Option<(String, i64, i64)>,
    /// Milestone 401: `K=...:term`, the K= stop is graceful (SIGTERM, then SIGKILL after 10 s).
    pub kt: bool,
    /// `J=<target>@<at>[+<back>]` (Milestone 401): a member removed from its cluster by the
    /// group's `remove:` command, and added again by its `add:` before step at+back.
    pub j: Option<(String, i64, Option<i64>)>,
    /// N=svc@a-b:netem
    pub n: Option<(String, i64, i64, Kinds)>,
    /// C=at
    pub c: Option<i64>,
    /// Knob tokens (M, R, a manifest's; "-" = a placeholder draw), in insertion order.
    pub knobs: Vec<(String, KV)>,
    pub p: Option<Pause>,
    /// T=at:delta
    pub t: Option<(i64, i64)>,
    /// T=at:@point (Milestone 225): the point's text; then `t`'s delta is 0.
    pub tp: Option<String>,
    /// `T=<svc>@<at>:<change>` (Milestones 372 and 375): one service's own clock, a step or a
    /// drift, in token order; printed after the guest's `T=`.
    pub ts: Vec<(String, i64, hydo_schedule::ServiceClockChange)>,
    /// O=svc@a-b:dir:netem
    pub o: Option<(String, i64, i64, String, Kinds)>,
    /// `N=svc@at~off:dur` (Milestone 393): a timed cut of one service's link, printed after X=.
    pub lc: Option<(String, i64, i64, i64)>,
    /// `Q=n[d]`
    pub cq: Option<(i64, bool)>,
    /// X=svc@at~off
    pub x: Option<(String, i64, i64)>,
    pub b: Option<String>,
    pub f: Option<Fc>,
    pub h: Vec<H>,
    pub w: Option<String>,
    pub tj: Option<Tj>,
    pub pp: Option<i64>,
    pub xt: Option<(u64, i64, i64)>,
    pub pct: Option<(u64, i64, i64)>,
    pub cf: Option<i64>,
    /// q= qs= (vCPU turns)
    pub q: Option<(i64, u64)>,
    /// qb=len:q:pm qbs=seed
    pub qb: Option<(i64, i64, i64, u64)>,
    pub rb: Option<i64>,
    /// A= reactions (M139), in token order.
    pub a: Vec<Ra>,
    /// G=target@at[+down]:what (corruption of the files of a service, a list of services or a
    /// group's selector, Milestone 245).
    pub g: Option<Gz>,
    /// L=svc@at+down[:strict] (a power loss of one service; the last field is `:strict`,
    /// Milestone 245).
    pub l: Option<(String, i64, i64, bool)>,
    /// U= upgrades (Milestone 238), each the text after `U=`, in token order.
    pub u: Vec<String>,
    /// I= (Milestone 258): the walk of `browser.explore`, the text after `I=`.
    pub i: Option<String>,
    /// The block faults' host tokens (Milestone 313: `torn=`, `mis=`, `lse=`, `hang=`), each as
    /// written, in order; printed after `rb=`.
    pub blk: Vec<String>,
}

/// The disk's seed that a schedule's text names (Milestone 339): `s.dseed` where it decides a
/// fault, and 0 where it decides nothing. The disk's seed decides `disk=ioerr:P`'s and
/// `disk=lying:P`'s requests and the block faults (`torn=`, `mis=`, `lse=`, `hang=`). With
/// `disk=none`, and with `disk=cut` without a block fault, the guest sees nothing of it, but
/// every engine's fingerprint covers it, so two such schedules that differ only in it were two
/// runs of one guest with two fingerprints. With 0 they are one text, and the explorer runs a
/// repeated text once ([`crate::pool`]). The seed is still drawn, so every later draw of a
/// generator stays where it was.
pub fn dseed_shown(s: &S) -> u64 {
    if (s.disk == "none" || s.disk == "cut") && s.blk.is_empty() {
        0
    } else {
        s.dseed
    }
}

/// The text of one `T=<svc>@<at>:<change>` token (Milestone 375).
pub fn render_ts(svc: &str, at: i64, change: &hydo_schedule::ServiceClockChange) -> String {
    format!("T={svc}@{at}:{change}")
}

/// A G= token: (target, step, steps down or None for in place, the corruption's text). The
/// target is a service, a list `a,b` or a group's selector `<group>.<selector>` (Milestone 245).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gz {
    pub svc: String,
    pub at: i64,
    pub down: Option<i64>,
    pub how: String,
}

/// The text of a G= token.
pub fn render_g(g: &Gz) -> String {
    match g.down {
        Some(d) => format!("G={}@{}+{d}:{}", g.svc, g.at, g.how),
        None => format!("G={}@{}:{}", g.svc, g.at, g.how),
    }
}

impl S {
    pub fn new(disk: &str, dseed: u64) -> S {
        S {
            disk: disk.to_string(),
            dseed,
            ..S::default()
        }
    }

    pub fn knob(&self, tok: &str) -> Option<&KV> {
        self.knobs.iter().find(|(t, _)| t == tok).map(|(_, v)| v)
    }

    /// `s[tok] = v` (in place when present, else appended).
    pub fn set_knob(&mut self, tok: &str, v: KV) {
        if let Some(e) = self.knobs.iter_mut().find(|(t, _)| t == tok) {
            e.1 = v;
        } else {
            self.knobs.push((tok.to_string(), v));
        }
    }

    pub fn pop_knob(&mut self, tok: &str) {
        self.knobs.retain(|(t, _)| t != tok);
    }

    pub fn disk_is(&self, prefix: &str) -> bool {
        self.disk.starts_with(prefix)
    }
}

/// explore.py `netem_args(kinds)`.
pub fn netem_args(kinds: &[(String, i64)]) -> String {
    let mut out: Vec<String> = Vec::new();
    let has_delay = kinds.iter().any(|(k, _)| k == "delay");
    for (k, v) in kinds {
        if k == "delay" {
            out.push("delay".into());
            out.push(format!("{v}ms"));
        } else if k == "slot" {
            // Milestone 559 (tentative number): lockstep slots, `slot,<ms>ms`
            out.push("slot".into());
            out.push(format!("{v}ms"));
        } else if k == "reorder" {
            if !has_delay {
                out.push("delay".into());
                out.push("20ms".into());
            }
            out.push("reorder".into());
            out.push(format!("{v}%"));
        } else {
            out.push(k.clone());
            out.push(format!("{v}%"));
        }
    }
    out.join(",")
}

/// explore.py `render_fc(f)`.
pub fn render_fc(f: &Fc) -> String {
    format!(
        "F={}{}{}@{}#{}{}:{}",
        f.svc,
        f.dir,
        f.peer,
        f.step,
        f.n,
        match &f.matched {
            Some(m) if !m.is_empty() => format!(":{m}"),
            _ => String::new(),
        },
        f.dur
    )
}

/// explore.py `render_h(h)`.
pub fn render_h(h: &H) -> String {
    let rules: Vec<String> = h
        .rules
        .iter()
        .map(|(k, v)| match v {
            RV::None => k.clone(),
            RV::Int(i) => format!("{k}={i}"),
            RV::Str(s) => format!("{k}={s}"),
        })
        .collect();
    format!("H={}@{}-{}:{}", h.target, h.a, h.b, rules.join(","))
}

/// explore.py `render_tj(tj)`.
pub fn render_tj(tj: &Tj) -> String {
    match tj {
        Tj::X(kd) => format!(
            " tjx={}",
            kd.iter()
                .map(|(k, d)| format!("{k}:{d}"))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Tj::Seed {
            seed,
            pm,
            max,
            lo,
            hi,
        } => {
            let mut t = format!(" tj={seed:x} tjpm={pm} tjmax={max}");
            if *lo != 0 || *hi != 0 {
                t.push_str(&format!(" tjlo={lo} tjhi={hi}"));
            }
            t
        }
    }
}

/// explore.py `render_preempt(s)`.
pub fn render_preempt(s: &S) -> String {
    let mut out = s.pp.map(|p| format!(" pp={p}")).unwrap_or_default();
    if let Some((a, b, c)) = s.xt {
        out.push_str(&format!(" xt={a:x} xtr={b} xtpm={c}"));
    }
    if let Some((a, b, c)) = s.pct {
        out.push_str(&format!(" pct={a:x} pctn={b} pctk={c}"));
    }
    out
}

/// explore.py `render_turns(s)`.
pub fn render_turns(s: &S) -> String {
    let mut out = String::new();
    if let Some((q, qs)) = s.q {
        if q != 0 {
            out.push_str(&format!(" q={q}"));
        }
        if qs != 0 {
            out.push_str(&format!(" qs={qs:x}"));
        }
    }
    if let Some((a, b, c, d)) = s.qb {
        out.push_str(&format!(" qb={a}:{b}:{c} qbs={d:x}"));
    }
    out
}
