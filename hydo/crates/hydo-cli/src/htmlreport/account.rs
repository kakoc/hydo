//! The account of a failure (Milestone 567, tentative number; docs/design/explain-failure.md):
//! six short answers for a developer who has never heard of deterministic testing. What the app
//! promised, what hydo did and when, what happened instead, the likely cause in the app, how to
//! see it again, and how sure hydo is. Every sentence comes from a rule over the run's own files
//! (the verdict, the consoles' history and fault records, the services' logs, the diagnosis, the
//! repeats), so one run directory always gives one account.

pub mod lines;

use super::page::{code, copy_block, cut, esc, md};
use super::story::{self, Project};
use crate::inspect::drive::{Conv, RunFiles};
use crate::inspect::work::quote;
use hydo_explore::advice::{self, Attention, What};
use hydo_results::Run;
use hydo_schedule::describe;
use hydo_schedule::Schedule;
use serde_json::Value;
use std::path::Path;

/// The most ids a sentence names before "and N more".
const IDS: usize = 4;
/// The longest quoted line.
const QUOTE: usize = 220;

/// The account of one failed run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    /// What broke, in a few words (the page's title).
    pub title: String,
    /// What the app promised: the check's own words, and what its claim means.
    pub promised: Vec<String>,
    /// What hydo did, with its timing against what the app did.
    pub did: Vec<String>,
    /// What happened instead: the broken promise with its ids and values.
    pub instead: Vec<String>,
    /// Lines of the run that show it (a check's output, a read-back), quoted as they are.
    pub instead_quotes: Vec<String>,
    /// The likely cause, in sentences.
    pub cause: Vec<String>,
    /// Log lines behind the cause, each `(service, line)`.
    pub cause_quotes: Vec<(String, String)>,
    /// The places in the code that the logs and the stacks name.
    pub code: Vec<String>,
    /// The command that runs it again, exactly.
    pub again: String,
    /// The command that opens the moment it failed.
    pub look: Option<String>,
    /// The contrast runs (Milestone 570, tentative number): each outcome in words and the
    /// command that runs it.
    pub contrasts: Vec<(String, String)>,
    /// How sure hydo is.
    pub sure: String,
}

// ------------------------------------------------------------------ what the consoles say

/// One record of the consoles, in the order of the run.
#[derive(Clone, Debug, PartialEq)]
enum Rec {
    /// A history record (`HYDO-HIST <history> <process> <type> <time> <op> <args>...`).
    Op {
        ty: String,
        /// The guest's time in seconds.
        secs: f64,
        op: String,
        /// The items the record names, each its id and its system id (`o=`).
        ids: Vec<String>,
        sys: Vec<Option<String>>,
        /// A read-back's items whose effect is not there (`f=0`).
        gone: Vec<String>,
    },
    /// A fault, a restart or the end of a fault, as the controller noted it.
    Fault {
        /// The words of the note (`story::fault_words`).
        words: String,
        kind: FaultKind,
        service: Option<String>,
        /// The workload step it came before (`before step 5`).
        step: Option<u64>,
        /// The guest's time in seconds, when a `HYDO-FAULT` record gave it.
        secs: Option<f64>,
    },
    /// The machine started again after a power cut.
    Recovery,
    /// A test command started (`HYDO-CMD start`): its command's name.
    CmdStart { cmd: String },
    /// A test command ended (`HYDO-CMD end`).
    CmdEnd,
    /// An error line of a service (`HYDO-ERRLOG`): the service, how often, the step, the line.
    ErrLog {
        service: String,
        n: u64,
        at: String,
        line: String,
    },
    /// A line a check or the client printed in the check phase.
    Said(String),
    /// The ids the workload had confirmed (`hydo-explore-acked:`), in their order.
    Acked(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaultKind {
    Kill,
    Pause,
    Resume,
    Restart,
    Cut,
    PowerLoss,
    Clock,
    Network,
    Other,
}

impl FaultKind {
    /// A fault that starts a window (its end is a restart or a resume).
    fn starts(self) -> bool {
        !matches!(self, FaultKind::Resume | FaultKind::Restart)
    }
}

fn fault_kind(note: &str) -> FaultKind {
    let t = note.strip_prefix("hydo-ob: ").unwrap_or(note);
    let p = |x: &str| t.starts_with(x);
    if p("KILLED") {
        FaultKind::Kill
    } else if p("PAUSED") {
        FaultKind::Pause
    } else if p("RESUMED") {
        FaultKind::Resume
    } else if p("restarting") {
        FaultKind::Restart
    } else if p("POWER CUT") {
        FaultKind::Cut
    } else if p("POWER LOSS") {
        FaultKind::PowerLoss
    } else if p("CLOCK JUMP") {
        FaultKind::Clock
    } else if p("NET FAULT") || p("LINK FAULT") || p("PARTITION") {
        FaultKind::Network
    } else {
        FaultKind::Other
    }
}

/// The service a controller note names after its first word (`KILLED redis before step 3`).
fn note_service(note: &str) -> Option<String> {
    let t = note.strip_prefix("hydo-ob: ").unwrap_or(note);
    let mut w = t.split_whitespace();
    let first = w.next()?;
    let rest: Vec<&str> = w.collect();
    let svc = match first {
        "KILLED" | "PAUSED" | "RESUMED" | "restarting" => rest.first().copied(),
        "NET" | "POWER" | "LINK" => rest.get(1).copied(),
        _ => None,
    }?;
    let svc = svc.trim_end_matches("'s").trim_end_matches(',');
    (!svc.is_empty() && svc != "nothing" && !svc.contains('(')).then(|| svc.to_string())
}

/// An item of a history record: its id, its system id (`r0-1;o=kTKA4e.png` gives `r0-1` and
/// `kTKA4e.png`), and whether a read-back says that its effect is not there (`f=0`).
fn item_of(item: &str) -> Option<(String, Option<String>, bool)> {
    let mut parts = item.split(';');
    let id = parts.next().filter(|x| !x.is_empty())?;
    let (mut o, mut gone) = (None, false);
    for a in parts {
        if let Some(x) = a.strip_prefix("o=").filter(|x| !x.is_empty() && *x != "%") {
            o = Some(unescape(x));
        }
        if a == "f=0" {
            gone = true;
        }
    }
    Some((unescape(id), o, gone))
}

/// The arguments of a history operation that are items: after the channel of a send or a
/// read-back, after the channel and the group of a receive or an acknowledgement, none of a
/// subscription, and the first argument (the key) of other histories' operations.
fn items_of<'a>(op: &str, args: &[&'a str]) -> Vec<&'a str> {
    let skip = match op {
        "send" | "status" => 1,
        "recv" | "ack" | "nack" | "extend" => 2,
        "sub" | "commit" | "drained" => return Vec::new(),
        // another history's operation: its arguments that look like ids (a letter and a digit:
        // `k1`, `pair.10.1`), not a history's or a key space's name, not a plain number
        _ => {
            return args
                .iter()
                .copied()
                .filter(|a| {
                    a.chars().any(|c| c.is_ascii_alphabetic())
                        && a.chars().any(|c| c.is_ascii_digit())
                })
                .collect()
        }
    };
    args.get(skip..).unwrap_or(&[]).to_vec()
}

/// A history value with its `%XX` escapes decoded.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The step a controller note names (`before step 5`).
fn step_of(note: &str) -> Option<u64> {
    let i = note.find("before step ")?;
    note[i + "before step ".len()..]
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// A fault's words without its step (`` `redis` was paused after 5 steps `` is `` `redis` was
/// paused ``), for a sentence that says when by the app's own requests.
fn without_step(words: &str) -> String {
    for w in [" after ", " before the first step"] {
        if let Some(i) = words.find(w) {
            let rest = &words[i..];
            if rest.contains("step") && !rest.contains(',') {
                return words[..i].to_string();
            }
        }
    }
    words.to_string()
}

/// The steps of a composed workload are its test commands: "after 3 steps" says "after 3 test
/// commands" when the run ran test commands.
fn steps_words(words: &str, commands: bool) -> String {
    if !commands {
        return words.to_string();
    }
    words
        .replace(" steps", " test commands")
        .replace(" step", " test command")
}

/// The window of the faults that a workload step was in, in words: "while `redis` was paused".
fn window_of(recs: &[Rec], step: u64) -> Option<String> {
    let faults: Vec<(FaultKind, Option<String>, Option<u64>)> = recs
        .iter()
        .filter_map(|r| match r {
            Rec::Fault {
                kind,
                service,
                step,
                ..
            } => Some((*kind, service.clone(), *step)),
            _ => None,
        })
        .collect();
    let first = faults.iter().find(|f| f.0.starts())?;
    if first.2.is_some_and(|s| step < s) {
        return Some("before the faults".into());
    }
    for (i, f) in faults.iter().enumerate() {
        if !f.0.starts() || f.2.is_some_and(|s| step < s) {
            continue;
        }
        let end = faults[i + 1..]
            .iter()
            .find(|g| !g.0.starts() && (g.1 == f.1 || f.1.is_none()))
            .and_then(|g| g.2);
        if end.is_none_or(|e| step < e) {
            let who = f.1.as_ref().map(|s| format!("`{s}`")).unwrap_or_default();
            return Some(match f.0 {
                FaultKind::Pause => format!("while {who} was paused"),
                FaultKind::Kill => format!("while {who} was down"),
                FaultKind::Network => "during the network fault".into(),
                FaultKind::Clock => "after the clock jumped".into(),
                _ => continue,
            });
        }
    }
    None
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

/// The records of one console's text. `check` is true from the controller's `command: go` on
/// (the check phase), where the client's own lines are kept.
fn records_of(text: &str, recovery: bool, out: &mut Vec<Rec>) {
    if recovery {
        out.push(Rec::Recovery);
    }
    let mut check = recovery;
    for raw in text.lines() {
        let l = raw.trim_end();
        if let Some(r) = l.strip_prefix("HYDO-HIST ") {
            let w: Vec<&str> = r.split_whitespace().collect();
            if w.len() < 5 {
                continue;
            }
            let ty = w[2];
            let Ok(t) = w[3].parse::<f64>() else {
                continue;
            };
            let op = w[4].to_string();
            let args: Vec<&str> = w.get(5..).unwrap_or(&[]).to_vec();
            let (mut ids, mut sys, mut gone) = (Vec::new(), Vec::new(), Vec::new());
            for (id, o, g) in items_of(&op, &args).iter().filter_map(|i| item_of(i)) {
                if g {
                    gone.push(id.clone());
                }
                ids.push(id);
                sys.push(o);
            }
            out.push(Rec::Op {
                ty: ty.to_string(),
                secs: t / 1e9,
                op,
                ids,
                sys,
                gone,
            });
        } else if let Some(r) = l.strip_prefix("HYDO-FAULT ") {
            // the time of the last fault note: `up_before_ms=` (the guest's uptime)
            let ms = field(r, "up_before_ms").and_then(|x| x.parse::<f64>().ok());
            if let Some(Rec::Fault { secs, .. }) = out
                .iter_mut()
                .rev()
                .find(|x| matches!(x, Rec::Fault { .. }))
            {
                if secs.is_none() {
                    *secs = ms.map(|m| m / 1000.0);
                }
            }
        } else if let Some(r) = l.strip_prefix("HYDO-CMD start ") {
            let cmd = field(r, "cmd").unwrap_or("").to_string();
            out.push(Rec::CmdStart { cmd });
        } else if l.starts_with("HYDO-CMD end ") {
            out.push(Rec::CmdEnd);
        } else if let Some(r) = l.strip_prefix("HYDO-ERRLOG ") {
            let Ok(v) = serde_json::from_str::<Value>(r) else {
                continue;
            };
            let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            out.push(Rec::ErrLog {
                service: s("svc"),
                n: v.get("n").and_then(Value::as_u64).unwrap_or(1),
                at: v
                    .get("at")
                    .map(|a| {
                        a.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| a.to_string())
                    })
                    .unwrap_or_default(),
                line: s("ex"),
            });
        } else if let Some(r) = l.strip_prefix("hydo-explore-acked:") {
            let ids: Vec<String> = r
                .split_whitespace()
                .filter(|w| !w.contains('='))
                .map(str::to_string)
                .collect();
            out.push(Rec::Acked(ids));
        } else if let Some(note) = l.strip_prefix("hydo-ob: ") {
            if note.starts_with("command: go") {
                check = true;
                continue;
            }
            let kind = fault_kind(note);
            if kind == FaultKind::Other {
                continue;
            }
            // a restart by a restart policy is the service's own story, not a fault of hydo's
            if kind == FaultKind::Restart && note.contains("restart: ") {
                continue;
            }
            let Some(words) = story::fault_words(l) else {
                continue;
            };
            out.push(Rec::Fault {
                words: words.trim_end_matches('.').to_string(),
                kind,
                service: note_service(note),
                step: step_of(note),
                secs: None,
            });
        } else if check && !l.is_empty() && !l.starts_with("HYDO-") && !l.starts_with("hydo-") {
            out.push(Rec::Said(l.to_string()));
        }
    }
}

/// The records of a run's consoles, the run's first, then the recovery boot's.
fn console_records(dir: &Path, run: &Run, files: &RunFiles) -> Vec<Rec> {
    let own = [files.console(Conv::Run), files.console(Conv::Recovery)];
    let names: Vec<String> = match &run.artifacts {
        Some(a) if !a.consoles.is_empty() && own[0] == "one.log" => a.consoles.clone(),
        _ => own.to_vec(),
    };
    let mut out = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let Ok(t) = std::fs::read(dir.join(n)) else {
            continue;
        };
        records_of(
            &String::from_utf8_lossy(&t),
            i > 0 && n.contains("recovery"),
            &mut out,
        );
    }
    out
}

// ------------------------------------------------------------------ ids and when they were confirmed

/// The ids the failing words name: every id that the run's history records or the confirmed
/// list carry and that the words name as a whole word, in the order the words name them.
fn witnesses(words: &str, recs: &[Rec], readback: bool) -> Vec<String> {
    // each known word, and the item id it stands for (a system id stands for its item)
    let mut known: Vec<(&str, &str)> = Vec::new();
    for r in recs {
        match r {
            Rec::Op { ids, sys, .. } => {
                for (i, id) in ids.iter().enumerate() {
                    known.push((id, id));
                    if let Some(Some(o)) = sys.get(i) {
                        known.push((o, id));
                    }
                }
            }
            Rec::Acked(ids) => known.extend(ids.iter().map(|x| (x.as_str(), x.as_str()))),
            _ => {}
        }
    }
    let mut out: Vec<String> = Vec::new();
    for w in words.split(|c: char| c.is_whitespace() || ",;()[]{}\"'`=".contains(c)) {
        let w = w.trim_end_matches([':', '.']);
        if w.len() < 2 {
            continue;
        }
        if let Some((_, id)) = known.iter().find(|(k, _)| *k == w) {
            if !out.iter().any(|x| x == id) {
                out.push(id.to_string());
            }
        }
    }
    // a read-back's items whose effect is not there, after a confirmed send (the witnesses of a
    // broken `acked-outcome` claim)
    for r in recs.iter().filter(|_| readback) {
        if let Rec::Op { op, gone, .. } = r {
            if op != "status" {
                continue;
            }
            for g in gone {
                if !out.contains(g) && confirmed_at(recs, g).is_some() {
                    out.push(g.clone());
                }
            }
        }
    }
    out
}

/// Where an id was confirmed: the index of its first `ok` record among the records, and the
/// guest's time then.
fn confirmed_at(recs: &[Rec], id: &str) -> Option<(usize, f64)> {
    recs.iter().enumerate().find_map(|(i, r)| match r {
        Rec::Op {
            ty, secs, op, ids, ..
        } if ty == "ok" && op != "status" && ids.iter().any(|x| x == id) => Some((i, *secs)),
        _ => None,
    })
}

/// The confirmed operations of the run (each `ok` record but the read-back), in order.
fn confirmations(recs: &[Rec]) -> Vec<(usize, f64, String)> {
    recs.iter()
        .enumerate()
        .filter_map(|(i, r)| match r {
            Rec::Op {
                ty, secs, op, ids, ..
            } if ty == "ok" && !matches!(op.as_str(), "status" | "recv" | "drained" | "sub") => {
                ids.first().map(|id| (i, *secs, id.clone()))
            }
            _ => None,
        })
        .collect()
}

/// A list of ids for a sentence: `a`, `b`, `c` and 9 more.
fn id_list(ids: &[String]) -> String {
    let shown: Vec<String> = ids.iter().take(IDS).map(|i| format!("`{i}`")).collect();
    if ids.len() > IDS {
        format!("{} and {} more", shown.join(", "), ids.len() - IDS)
    } else {
        describe::and_list(&shown)
    }
}

/// Seconds in words: `0.2 s`, `3 s`, `1 min 10 s`.
fn secs_words(s: f64) -> String {
    let s = s.max(0.0);
    if s < 10.0 {
        let r = (s * 10.0).round() / 10.0;
        if r.fract() == 0.0 {
            format!("{} s", r as u64)
        } else {
            format!("{r:.1} s")
        }
    } else if s < 120.0 {
        format!("{} s", s.round() as u64)
    } else {
        describe::duration(s.round() as u64)
    }
}

/// The system's name inside a sentence: "your system" when the project has no name.
fn sys_name(pr: &Project) -> String {
    if pr.named {
        pr.system.clone()
    } else {
        "your system".into()
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

// ------------------------------------------------------------------ the promise

/// What a messages claim promises, in words (the claim's id after the check's).
fn claim_words(claim: &str) -> Option<&'static str> {
    Some(match claim {
        "no-loss" | "delivery" => "every message it accepted reaches a consumer",
        "acked-outcome" => "every operation it confirmed ends as it answered",
        "no-phantom" => "nothing reaches a consumer that nobody sent",
        "one-effect" | "effects" => "a request takes effect at most once",
        "no-redelivery" | "after-ack" => {
            "a message that a consumer acknowledged is not delivered again"
        }
        "lease" => "a message is not delivered again while a consumer holds it",
        "order" => "messages arrive in the order they were sent",
        "duplicates" => "a message is not delivered twice",
        "fan-out" => "every group receives every message",
        _ => return None,
    })
}

/// The check's own words: the manifest's `msg:`, else the message of the assertion or the
/// property of that id (a script's `# hydo-msg:` line).
fn check_words(run: &Run, pr: &Project, id: &str) -> Option<String> {
    let base = id.split('.').next().unwrap_or(id);
    pr.checks
        .get(id)
        .or_else(|| pr.checks.get(base))
        .cloned()
        .or_else(|| {
            run.findings
                .iter()
                .filter(|f| (f.id == id || f.id == base) && f.kind != hydo_results::kind::INVARIANT)
                .map(|f| f.message.trim())
                .find(|m| !m.is_empty() && !m.contains("VIOLATION"))
                .map(str::to_string)
        })
        .or_else(|| {
            run.properties.as_ref().and_then(|t| {
                t.properties
                    .iter()
                    .find(|p| (p.id == id || p.id == base) && !p.message.trim().is_empty())
                    .map(|p| p.message.clone())
            })
        })
}

fn promised(run: &Run, pr: &Project, what: &What) -> Vec<String> {
    let mut out = Vec::new();
    match what {
        What::Check { id: Some(id), .. } => {
            let base = id.split('.').next().unwrap_or(id);
            let claim = id.split_once('.').map(|(_, c)| c);
            match check_words(run, pr, id) {
                Some(w) => {
                    // a claim's id after the words (`...: no-loss`) says nothing more
                    let w = w.trim().trim_end_matches('.');
                    let w = claim
                        .and_then(|c| w.strip_suffix(&format!(": {c}")))
                        .unwrap_or(w);
                    out.push(format!(
                        "{}, as your check `{base}` says.",
                        story::capitalize(w)
                    ))
                }
                None => match claim.and_then(claim_words) {
                    Some(c) => {
                        out.push(format!("{}: {c}, as your check `{base}` says.", pr.system))
                    }
                    None => out.push(format!("Your check `{base}` holds.")),
                },
            }
        }
        What::NoRestart { service } => out.push(format!(
            "{} starts again after the faults, with the data it had committed{}. hydo checks \
             this for every system.",
            service
                .as_ref()
                .map(|s| format!("`{s}`"))
                .unwrap_or_else(|| "Every service".into()),
            if run.schedule.contains("disk=cut") || run.schedule.contains(" C=") {
                " before the power cut"
            } else {
                ""
            }
        )),
        What::Check { id: None, .. } | What::Error { .. } | What::ErrorLine { .. } => {}
    }
    out
}

// ------------------------------------------------------------------ what hydo did

/// How many test commands started in one round at most, from the consoles.
fn at_once(recs: &[Rec]) -> usize {
    let (mut open, mut best) = (0usize, 0usize);
    for r in recs {
        match r {
            Rec::CmdStart { .. } => {
                open += 1;
                best = best.max(open);
            }
            Rec::CmdEnd => open = open.saturating_sub(1),
            _ => {}
        }
    }
    best
}

/// The test commands the run started, each with how often, in the order of their first start.
fn commands_run(recs: &[Rec]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for r in recs {
        if let Rec::CmdStart { cmd } = r {
            match out.iter_mut().find(|(c, _)| c == cmd) {
                Some(e) => e.1 += 1,
                None => out.push((cmd.clone(), 1)),
            }
        }
    }
    out
}

/// What a workload command says it does: the first comment line of its file in the project's
/// `workload/` folder that is not one of hydo's own settings (`# hydo: timeout=100`).
fn command_words(pr: &Project, cmd: &str) -> Option<String> {
    let dir = pr.dir.as_ref()?;
    let text = [
        dir.join("hydo").join("workload").join(cmd),
        dir.join("workload").join(cmd),
    ]
    .iter()
    .find_map(|p| std::fs::read_to_string(p).ok())?;
    let mut words = String::new();
    for l in text.lines().map(str::trim) {
        let Some(c) = l.strip_prefix('#').map(str::trim) else {
            if words.is_empty() {
                continue;
            }
            break;
        };
        if c.is_empty() || c.starts_with('!') || c.starts_with("hydo") {
            if words.is_empty() {
                continue;
            }
            break;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(c);
    }
    // the first sentence, at most 140 characters
    let first = match words.find(". ") {
        Some(i) => &words[..i],
        None => words.trim_end_matches('.'),
    };
    (!first.is_empty()).then(|| {
        let c = cut(first, 140);
        if c.contains('(') && !c.contains(')') {
            c.split(" (").next().unwrap_or(&c).to_string()
        } else {
            c
        }
    })
}

/// Whether the run's requests ran at the same moment: two test commands at once, or a command
/// that the composer may run beside others (`parallel_driver_`) and that says it sends at once.
fn concurrent(recs: &[Rec], pr: &Project) -> bool {
    at_once(recs) > 1
        || commands_run(recs).iter().any(|(c, _)| {
            command_words(pr, c).is_some_and(|w| {
                let w = w.to_lowercase();
                w.contains("at once") || w.contains("concurrent") || w.contains("same moment")
            })
        })
}

/// What a run says about itself for its contrast runs (Milestone 570, tentative number).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunFacts {
    /// Its requests ran at the same moment ([`concurrent`]).
    pub concurrent: bool,
    /// A test command says that it sends its requests at once by itself.
    pub sends_at_once: bool,
    /// The guest's time of its first fault, in seconds.
    pub fault_s: Option<f64>,
    /// The default composition's `p`, `q` and `r` (`HYDO-COMPOSE plan W=- ...`).
    pub compose: Option<(u64, Option<u64>, u64)>,
}

/// [`RunFacts`] of a run whose files `files` names, with the project when it is known.
pub fn run_facts_with(dir: &Path, run: &Run, files: &RunFiles, pr: Option<&Project>) -> RunFacts {
    let own;
    let pr = match pr {
        Some(p) => p,
        None => {
            let image = run.image.as_ref().map(|i| i.path.as_str());
            own = story::project(dir, image, &[]);
            &own
        }
    };
    let recs = console_records(dir, run, files);
    let sends_at_once = commands_run(&recs).iter().any(|(c, _)| {
        command_words(pr, c).is_some_and(|w| {
            let w = w.to_lowercase();
            w.contains("at once") || w.contains("concurrent") || w.contains("same moment")
        })
    });
    let console = std::fs::read(dir.join(files.console(Conv::Run)))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    RunFacts {
        concurrent: at_once(&recs) > 1 || sends_at_once,
        sends_at_once,
        // the fault's own time, else the time of the last request the app answered before it
        // (a power cut has no `HYDO-FAULT` record)
        fault_s: recs
            .iter()
            .position(|r| matches!(r, Rec::Fault { kind, .. } if kind.starts()))
            .and_then(|i| match &recs[i] {
                Rec::Fault { secs: Some(s), .. } => Some(*s),
                _ => recs[..i].iter().rev().find_map(|r| match r {
                    Rec::Op { secs, .. } => Some(*secs),
                    _ => None,
                }),
            }),
        compose: crate::contrast::compose_of(&console),
    }
}

/// [`RunFacts`] of a run directory.
pub fn run_facts(dir: &Path, run: &Run) -> RunFacts {
    run_facts_with(dir, run, &RunFiles::default(), None)
}

/// The sentences of what hydo did: the disk's fault first, each fault with the app's last
/// confirmation before it, and the restart of the machine.
fn did(run: &Run, recs: &[Rec], pr: &Project) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let sched = Schedule::parse(&run.schedule).ok();
    if let Some(s) = &sched {
        match s.disk() {
            hydo_schedule::Disk::IoErr(_) => out.push(
                "hydo made the data disk fail some of its reads and writes with an I/O error."
                    .into(),
            ),
            hydo_schedule::Disk::Lying(_) => out.push(
                "hydo made the data disk throw away some writes that it had confirmed.".into(),
            ),
            _ => {}
        }
    }
    // the network faults in the schedule's own words: the controller's note names only the link
    let net: Vec<String> = describe::describe_text(&run.schedule, &pr.knobs)
        .into_iter()
        .filter(|d| {
            d.kind
                .is_some_and(|k| k.contains("network") || k.contains("link"))
        })
        .map(|d| story::short(&d.sentence))
        .collect();
    let conf = confirmations(recs);
    let mut n = 0;
    for (i, r) in recs.iter().enumerate() {
        let Rec::Fault {
            words, kind, secs, ..
        } = r
        else {
            continue;
        };
        n += 1;
        if n > 4 {
            break;
        }
        let commands = recs.iter().any(|r| matches!(r, Rec::CmdStart { .. }));
        let mut s = match (kind, net.first()) {
            (FaultKind::Network, Some(w)) => w.trim_end_matches('.').to_string(),
            _ => words.clone(),
        };
        let mut timed = false;
        // a resume or a restart: how long after the fault it began
        if !kind.starts() {
            let svc = match r {
                Rec::Fault { service, .. } => service.clone(),
                _ => None,
            };
            let began = recs[..i].iter().rev().find_map(|x| match x {
                Rec::Fault {
                    kind: k2,
                    service: s2,
                    secs: t2,
                    ..
                } if k2.starts() && *s2 == svc => Some(*t2),
                _ => None,
            });
            if let (Some(Some(t0)), Some(t1)) = (began, secs) {
                s = format!("{} {} later", without_step(&s), secs_words(t1 - t0));
                timed = true;
            }
        }
        if kind.starts() {
            // the app's last confirmation before it
            let before: Vec<&(usize, f64, String)> = conf.iter().filter(|c| c.0 < i).collect();
            if let Some(last) = before.last() {
                let gap = secs.map(|t| t - last.1);
                if *kind != FaultKind::Network {
                    s = without_step(&s);
                }
                timed = true;
                s.push_str(&format!(
                    ", {} after {} confirmed `{}` ({} confirmed by then)",
                    match gap {
                        Some(g) if g >= 0.05 => secs_words(g),
                        _ => "right".into(),
                    },
                    sys_name(pr),
                    last.2,
                    plural(before.len(), "request", "requests")
                ));
            }
        }
        if !timed && *kind != FaultKind::Network {
            s = steps_words(&s, commands);
        }
        out.push(format!("{}.", sentence_start(&s)));
    }
    if recs.iter().any(|r| matches!(r, Rec::Recovery)) {
        out.push(format!(
            "Then the machine started again, and {} started from what the power cut had left \
             on its disk.",
            sys_name(pr)
        ));
    }
    let k = at_once(recs);
    let cmds = commands_run(recs);
    if n == 0 && out.is_empty() {
        out.push("hydo injected no fault.".into());
    }
    // what the workload did: its commands in their own words
    let only_network = recs
        .iter()
        .all(|r| !matches!(r, Rec::Fault { kind, .. } if *kind != FaultKind::Network));
    if !cmds.is_empty() && only_network {
        let list: Vec<String> = cmds
            .iter()
            .take(3)
            .map(|(c, times)| {
                let w = command_words(pr, c)
                    .map(|w| format!(" ({})", lower_first(&w)))
                    .unwrap_or_default();
                format!("`{c}` {}{w}", plural(*times, "time", "times"))
            })
            .collect();
        out.push(format!(
            "Your workload ran {}{}.",
            describe::and_list(&list),
            if k > 1 {
                format!(", up to {k} commands at the same moment")
            } else {
                String::new()
            }
        ));
    }
    out
}

/// A sentence's first letter as a capital, but hydo's name and a quoted name stay as written.
fn sentence_start(s: &str) -> String {
    if s.starts_with("hydo") || s.starts_with('`') {
        s.to_string()
    } else {
        story::capitalize(s)
    }
}

fn lower_first(s: &str) -> String {
    if s.starts_with('`') {
        return s.to_string();
    }
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ------------------------------------------------------------------ what happened instead

/// The verdict's words without its marks: `HYDO-ORACLE: VIOLATION [x] what` is `what`.
fn found_words(verdict: &str) -> String {
    let v = verdict.trim_start_matches("HYDO-ORACLE: ");
    let v = v
        .strip_prefix("VIOLATION ")
        .or_else(|| v.strip_prefix("ERROR "))
        .unwrap_or(v);
    let v = match v.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((_, r)) => r,
        None => v,
    };
    v.split(" order=").next().unwrap_or(v).trim().to_string()
}

/// A claim's sentence cut after its first witnesses: the part before the first `: `, then the
/// first `n` clauses of the list after it.
fn claim_head(summary: &str, n: usize) -> String {
    let Some((head, list)) = summary.split_once(": ") else {
        return cut(summary, 300);
    };
    let clauses: Vec<&str> = list.split("; ").collect();
    if clauses.len() <= n {
        return cut(summary, 400);
    }
    let more: usize = clauses
        .last()
        .and_then(|l| l.strip_prefix("and ").and_then(|r| r.split(' ').next()))
        .and_then(|x| x.parse().ok())
        .map_or(clauses.len() - n, |m: usize| m + clauses.len() - 1 - n);
    format!("{head}: {}; and {more} more", clauses[..n].join("; "))
}

/// Where each witness was confirmed against the faults: one sentence, or none when the run has
/// no history or no fault.
fn when_words(recs: &[Rec], ids: &[String], pr: &Project) -> Option<String> {
    let faults: Vec<(usize, FaultKind, Option<String>)> = recs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match r {
            Rec::Fault { kind, service, .. } => Some((i, *kind, service.clone())),
            _ => None,
        })
        .collect();
    let (first_i, first_k, first_s) = faults.iter().find(|f| f.1.starts())?.clone();
    // the end of the first fault's window: its resume or restart, else the end of the run
    let end_i = faults
        .iter()
        .find(|f| f.0 > first_i && !f.1.starts() && (f.2 == first_s || first_s.is_none()))
        .map(|f| f.0);
    let pos: Vec<usize> = ids
        .iter()
        .filter_map(|id| confirmed_at(recs, id).map(|c| c.0))
        .collect();
    let who = first_s
        .as_ref()
        .map(|s| format!("`{s}`"))
        .unwrap_or_else(|| "the system".into());
    let what = match first_k {
        FaultKind::Kill => format!("hydo killed {who}"),
        FaultKind::Pause => format!("hydo paused {who}"),
        FaultKind::Cut => "the power cut".to_string(),
        FaultKind::PowerLoss => format!("{who} lost power"),
        FaultKind::Clock => "the clock jumped".to_string(),
        FaultKind::Network => "the network fault".to_string(),
        _ => "the fault".to_string(),
    };
    let total = confirmations(recs).len();
    if !pos.is_empty() && pos.len() == ids.len() {
        let before = pos.iter().all(|p| *p < first_i);
        let during = pos
            .iter()
            .all(|p| *p > first_i && end_i.is_none_or(|e| *p < e));
        let others = total.saturating_sub(ids.len());
        let rest = if others > 0 {
            format!(
                " The check names none of the other {} that {} confirmed.",
                plural(others, "request", "requests"),
                sys_name(pr)
            )
        } else {
            String::new()
        };
        if before {
            // the time from the first of them to the last confirmation before the fault, when
            // that last one is one of them
            let conf = confirmations(recs);
            let last = conf.iter().filter(|c| c.0 < first_i).next_back();
            let first_t = ids
                .iter()
                .filter_map(|id| confirmed_at(recs, id).map(|c| c.1))
                .fold(f64::INFINITY, f64::min);
            let span = last
                .filter(|l| ids.contains(&l.2) && ids.len() > 1)
                .map(|l| l.1 - first_t)
                .filter(|d| *d >= 0.05);
            return Some(match span {
                Some(d) => format!(
                    "{} confirmed all {} in the {} before {what}.{rest}",
                    sys_name(pr),
                    ids.len(),
                    secs_words(d)
                ),
                None => format!("{} before {what}.{rest}", were_confirmed(ids)),
            });
        }
        if during {
            let window = match first_k {
                FaultKind::Pause => format!("while {who} was paused"),
                FaultKind::Kill => format!("while {who} was down"),
                _ => format!("after {what}"),
            };
            return Some(format!("{} {window}.{rest}", were_confirmed(ids)));
        }
        return None;
    }
    // no history of the ids: the confirmed list's order (OpnForm's answers)
    let acked: &Vec<String> = recs.iter().rev().find_map(|r| match r {
        Rec::Acked(a) => Some(a),
        _ => None,
    })?;
    if ids.is_empty() || acked.len() <= ids.len() {
        return None;
    }
    let prefix = ids.iter().all(|id| acked[..ids.len()].contains(id));
    prefix.then(|| {
        format!(
            "They are the first {} of the {} requests that {} confirmed, and the check names \
             none of the {} confirmed after them.",
            ids.len(),
            acked.len(),
            sys_name(pr),
            acked.len() - ids.len()
        )
    })
}

/// A list of ids with the system id of the first (`r0-0` (`5G23H4.png`)), when it has one.
fn id_list_sys(recs: &[Rec], ids: &[String]) -> String {
    let l = id_list(ids);
    let sys = ids.first().and_then(|first| {
        recs.iter().find_map(|r| match r {
            Rec::Op { ids: is, sys, .. } => is
                .iter()
                .position(|x| x == first)
                .and_then(|k| sys.get(k).cloned().flatten())
                .filter(|o| o != first),
            _ => None,
        })
    });
    match (sys, ids.first()) {
        (Some(o), Some(f)) => l.replacen(&format!("`{f}`"), &format!("`{f}` (`{o}`)"), 1),
        _ => l,
    }
}

/// "`m5` was confirmed", "All 4 were confirmed".
fn were_confirmed(ids: &[String]) -> String {
    match ids {
        [one] => format!("`{one}` was confirmed"),
        _ => format!("All {} were confirmed", ids.len()),
    }
}

fn instead(
    run: &Run,
    recs: &[Rec],
    what: &What,
    pr: &Project,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    let mut quotes: Vec<String> = Vec::new();
    let found = found_words(&run.verdict.text);
    let mut words_for_ids = found.clone();
    let mut claim_info: Option<(String, u64)> = None;
    let mut lost_total: u64 = 0;
    match what {
        What::Check { id, .. } => {
            // a messages claim: its sentence with the first witnesses
            let claim = id.as_ref().and_then(|id| {
                run.messages
                    .iter()
                    .flat_map(|m| m.claims.iter())
                    .find(|c| &c.id == id && c.status == "violated")
            });
            claim_info = claim.map(|c| (c.claim.clone(), c.judged));
            match claim {
                Some(c) => {
                    out.push(format!(
                        "Your check found: {}.",
                        claim_head(&c.summary, 2).trim_end_matches('.')
                    ));
                    words_for_ids.push(' ');
                    words_for_ids.push_str(&c.summary);
                }
                None => out.push(format!(
                    "Your check found: {}.",
                    cut(&found, 300).trim_end_matches('.')
                )),
            }
            for m in &run.messages {
                for l in m.measures.iter().flat_map(|x| x.lost.iter().flatten()) {
                    lost_total += l.count;
                    words_for_ids.push(' ');
                    words_for_ids.push_str(&l.first.join(" "));
                }
            }
        }
        What::NoRestart { service } => {
            let svc = service
                .clone()
                .or_else(|| crate::inspect::diagnose::verdict_service(&run.verdict.text));
            if let Some(d) = &run.diagnosis {
                let n = d
                    .exits
                    .iter()
                    .filter(|e| Some(&e.handle) == svc.as_ref() && e.signal_by_hydo != Some(true))
                    .count();
                let st = d.process.as_ref().map(|p| p.status).or_else(|| {
                    d.exits
                        .iter()
                        .find(|e| Some(&e.handle) == svc.as_ref())
                        .map(|e| e.status)
                });
                out.push(match (svc.as_ref(), st) {
                    (Some(s), Some(st)) if n > 1 => format!(
                        "`{s}` did not start again: it exited with status {st} at each of its {n} \
                         starts."
                    ),
                    (Some(s), Some(st)) => {
                        format!("`{s}` did not start again: it exited with status {st}.")
                    }
                    (Some(s), None) => format!("`{s}` did not start again."),
                    _ => "A service did not start again.".into(),
                });
            } else {
                out.push(match &svc {
                    Some(x) => format!("`{x}` did not start again after the faults."),
                    None => "A service did not start again after the faults.".into(),
                });
            }
        }
        What::Error { text } => out.push(format!("The run stopped with `{}`.", cut(text, 300))),
        What::ErrorLine { service, line } => {
            out.push(format!("`{service}` wrote `{}`.", cut(line, 200)))
        }
    }
    // the check's own lines that name what it found
    let failed_out: Vec<String> = run
        .findings
        .iter()
        .filter(|f| f.status != "ok")
        .find_map(|f| f.details.get("output").and_then(Value::as_array))
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for l in &failed_out {
        words_for_ids.push(' ');
        words_for_ids.push_str(l);
    }
    let readback =
        matches!(what, What::Check { id: Some(id), .. } if id.ends_with(".acked-outcome"));
    let mut ids = witnesses(&words_for_ids, recs, readback);
    // in the order the app confirmed them, when the history has each (a read-back lists them
    // sorted as text: `r0-0`, `r0-1`, `r0-10`)
    if ids.iter().all(|id| confirmed_at(recs, id).is_some()) {
        ids.sort_by_key(|id| confirmed_at(recs, id).map_or(0, |c| c.0));
    }
    // a claim of loss or of a lost effect: its ids in one sentence, in place of the claim's
    // technical words (a reader of Milestone 567: "judged operations", "process 5 at 218.535 s")
    let mut listed = false;
    if let (Some((claim, judged)), false) = (&claim_info, ids.is_empty()) {
        let after = if recs.iter().any(|r| matches!(r, Rec::Recovery)) {
            "After the restart, your"
        } else {
            "Your"
        };
        let n = (lost_total as usize).max(ids.len());
        let sentence = match claim.as_str() {
            "no-loss" | "delivery" => Some(format!(
                "Your check found {} that {} confirmed and that never arrived: {}.",
                plural(n, "message", "messages"),
                sys_name(pr),
                id_list_sys(recs, &ids)
            )),
            "acked-outcome" => Some(format!(
                "{after} check read back the {} that {} had confirmed, and {}: {}.",
                plural(*judged as usize, "write", "writes"),
                sys_name(pr),
                if ids.len() as u64 == *judged {
                    if ids.len() == 1 {
                        "it is not there".to_string()
                    } else {
                        "none of them is there".to_string()
                    }
                } else {
                    format!("{} of them are not there", ids.len())
                },
                id_list_sys(recs, &ids)
            )),
            _ => None,
        };
        if let Some(x) = sentence {
            out[0] = x;
            listed = true;
        }
    }
    if !ids.is_empty() && matches!(what, What::Check { .. }) {
        if let Some(w) = when_words(recs, &ids, pr) {
            let shown = out.join(" ");
            if listed || ids.len() == 1 || ids.iter().all(|i| has_word(&shown, i)) {
                out.push(w);
            } else {
                out.push(format!(
                    "The {} it names: {}. {w}",
                    plural(ids.len(), "request", "requests"),
                    id_list(&ids)
                ));
            }
        }
    }
    // the lines the check phase printed about a witness, then the check's own lines
    for r in recs {
        if let Rec::Said(l) = r {
            if !quotes.is_empty() {
                break;
            }
            if ids.iter().take(IDS).any(|id| has_word(l, id)) && !quotes.contains(l) {
                quotes.push(cut(l, QUOTE));
            }
        }
    }
    // the check's own lines that name one of the ids (a line of counts says what the verdict
    // says)
    for l in failed_out.iter().filter(|l| {
        !found.contains(l.trim())
            && if ids.is_empty() {
                // no known id: a line that names one of its own (`key k30`, `t42`)
                l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|w| {
                        w.chars().any(|c| c.is_ascii_alphabetic())
                            && w.chars().any(|c| c.is_ascii_digit())
                    })
            } else {
                ids.iter().any(|id| has_word(l, id))
            }
    }) {
        if quotes.len() >= 2 {
            break;
        }
        let c = cut(l, QUOTE);
        if !quotes.contains(&c) {
            quotes.push(c);
        }
    }
    (out, quotes, ids)
}

fn has_word(line: &str, w: &str) -> bool {
    line.split(|c: char| c.is_whitespace() || ",;()[]{}\"'`:=".contains(c))
        .any(|x| x.trim_end_matches('.') == w)
}

// ------------------------------------------------------------------ the likely cause

/// The cause that the fault and the broken promise point to, as one sentence.
fn fault_cause(
    recs: &[Rec],
    ids: &[String],
    what: &What,
    pr: &Project,
    run: &Run,
) -> Option<String> {
    let first = recs.iter().enumerate().find_map(|(i, r)| match r {
        Rec::Fault { kind, service, .. } if kind.starts() => Some((i, *kind, service.clone())),
        _ => None,
    });
    let sys = sys_name(pr);
    let lost = matches!(what, What::Check { .. }) && !ids.is_empty();
    let pos: Vec<usize> = ids
        .iter()
        .filter_map(|id| confirmed_at(recs, id).map(|c| c.0))
        .collect();
    let all_before =
        |i: usize| !pos.is_empty() && pos.len() == ids.len() && pos.iter().all(|p| *p < i);
    // a failing disk: the advice's words say it (`advice::problem`)
    if Schedule::parse(&run.schedule).is_ok_and(|s| {
        matches!(
            s.disk(),
            hydo_schedule::Disk::IoErr(_) | hydo_schedule::Disk::Lying(_)
        )
    }) {
        return None;
    }
    let cut_seen = recs.iter().any(|r| {
        matches!(
            r,
            Rec::Fault {
                kind: FaultKind::Cut | FaultKind::PowerLoss,
                ..
            }
        )
    });
    if let (true, What::NoRestart { service }) = (cut_seen, what) {
        let svc = service
            .clone()
            .or_else(|| crate::inspect::diagnose::verdict_service(&run.verdict.text));
        return Some(format!(
            "{} could not start from the files that the power cut left. A power cut keeps only \
             what a program had synced to the disk (fsync): a file written without a sync can \
             be empty or old after it.",
            svc.map(|s| format!("`{s}`"))
                .unwrap_or_else(|| "A service".into())
        ));
    }
    match (first, what) {
        (Some((_, FaultKind::Cut | FaultKind::PowerLoss, _)), _) if lost => {
            Some(format!(
            "{sys} confirmed {} before {} reached the disk. A power cut keeps only what a program \
             had synced to the disk (fsync); data that waits in memory for the kernel to write \
             it is lost.",
            if ids.len() == 1 { "it" } else { "them" },
            if ids.len() == 1 { "its data" } else { "their data" },
        ))
        }
        (Some((i, FaultKind::Kill, svc)), _) if lost => {
            let who = svc
                .map(|s| format!("`{s}`"))
                .unwrap_or_else(|| "the service".into());
            let ordered =
                all_before(i) || when_words(recs, ids, pr).is_some_and(|w| w.contains("first"));
            Some(if ordered {
                format!(
                    "What {who} held when hydo killed it did not survive its restart. A crash \
                     (SIGKILL) loses what a service kept only in memory, or wrote without a \
                     sync, and {sys} had answered before it was kept for good."
                )
            } else {
                format!(
                    "{sys} lost track of requests that {who} held when hydo killed it, and did \
                     not do them again after the restart."
                )
            })
        }
        (Some((_, FaultKind::Pause, svc)), _) if lost => {
            let who = svc
                .map(|s| format!("`{s}`"))
                .unwrap_or_else(|| "a service".into());
            Some(format!(
                "{sys} answered while {who} did not respond, and did not finish the work after \
                 {who} came back. A request that fails half way needs a retry, or a record that \
                 something later picks up."
            ))
        }
        (Some((_, FaultKind::Clock, _)), _) => Some(format!(
            "The clock jumped. Code that compares times, sorts by time or makes ids from the \
             clock sees times from the future or the past, and {sys} refused or lost what it \
             had stored with the other time."
        )),
        (Some((_, FaultKind::Network, _)), What::Check { .. }) | (None, What::Check { .. })
            if concurrent(recs, pr) =>
        {
            Some(
                "Requests that ran at the same moment broke the rule, so this is a race: each \
                 request checked the rule before the others had saved their changes. One request \
                 at a time keeps the rule. A lock or a database constraint over the check and the \
                 write makes it hold."
                    .to_string(),
            )
        }
        (Some((_, FaultKind::Network, _)), What::Check { .. }) => Some(format!(
            "hydo's network fault cut requests off half way, and {sys} did not end them cleanly. \
             A request whose answer is lost must be safe to send again, and what it began must \
             end or be undone."
        )),
        _ => None,
    }
}

/// The places in the code a text names, in words.
fn places_of(texts: &[&str]) -> Vec<String> {
    let all = texts.join("\n");
    lines::app_places(&all, 3)
        .into_iter()
        .map(|p| {
            if p.library {
                format!("{} (in a library)", p.words())
            } else {
                p.words()
            }
        })
        .collect()
}

/// The threads' places of `stacks-at-end.json`, as text.
fn stack_text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(hydo_control::resources::STACKS_AT_END)).unwrap_or_default()
}

fn cause(
    dir: &Path,
    run: &Run,
    recs: &[Rec],
    ids: &[String],
    what: &What,
    pr: &Project,
) -> (Vec<String>, Vec<(String, String)>, Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    let mut quotes: Vec<(String, String)> = Vec::new();
    if let Some(c) = fault_cause(recs, ids, what, pr, run) {
        out.push(c);
    }
    let d = run.diagnosis.as_ref();
    if let Some(l) = d.and_then(|d| d.likely.first()) {
        out.push(format!("{}.", cut(l, 500).trim_end_matches('.')));
    }
    // the services' error lines that the run's error scan read, the fault's service first
    let fault_svcs: Vec<String> = recs
        .iter()
        .filter_map(|r| match r {
            Rec::Fault {
                service: Some(s), ..
            } => Some(s.clone()),
            _ => None,
        })
        .collect();
    let mut errs: Vec<(String, u64, String, String)> = recs
        .iter()
        .filter_map(|r| match r {
            Rec::ErrLog {
                service,
                n,
                at,
                line,
            } => Some((service.clone(), *n, at.clone(), line.clone())),
            _ => None,
        })
        .collect();
    errs.sort_by_key(|e| !fault_svcs.contains(&e.0));
    for (svc, n, at, line) in errs.iter().take(2) {
        let when = if let Some(w) = at.parse::<u64>().ok().and_then(|st| window_of(recs, st)) {
            format!(", first {w}")
        } else if at.chars().all(|c| c.is_ascii_digit()) && !at.is_empty() {
            format!(", first in step {at}")
        } else {
            String::new()
        };
        out.push(format!(
            "`{svc}` logged this error {}{when}:",
            if *n == 1 {
                "once".to_string()
            } else {
                format!("{n} times")
            }
        ));
        quotes.push((
            svc.clone(),
            cut(
                &line.split_whitespace().collect::<Vec<_>>().join(" "),
                QUOTE,
            ),
        ));
    }
    // without an error scan: the error lines of the logs of the service that failed and of the
    // services the faults acted on (a service that did not start: its log's own cause lines)
    if errs.is_empty() {
        let recovery = d
            .and_then(|d| d.verdict_at.as_ref())
            .is_some_and(|p| p.conversation == "recovery");
        let failed = d.and_then(|d| d.service.clone());
        let mut svcs: Vec<String> = failed.iter().cloned().collect();
        for s in &fault_svcs {
            if !svcs.contains(s) {
                svcs.push(s.clone());
            }
        }
        let read = |n: &str| {
            std::fs::read(dir.join("logs").join(format!("{n}.log")))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .ok()
        };
        for svc in svcs.iter().take(3) {
            if quotes.len() >= 3 {
                break;
            }
            let log = recovery
                .then(|| read(&format!("recovery-{svc}")))
                .flatten()
                .or_else(|| read(svc))
                .unwrap_or_default();
            let mut picked: Vec<(String, usize)> = Vec::new();
            if Some(svc) == failed.as_ref() {
                picked = crate::inspect::diagnose::cause_lines(&log)
                    .into_iter()
                    .map(|l| (l, 1))
                    .collect();
            }
            if picked.is_empty() {
                picked = lines::error_lines(&log, 2, QUOTE);
            }
            for (l, n) in picked.into_iter().take(2) {
                let l = cut(&l, QUOTE);
                quotes.push((
                    svc.clone(),
                    if n > 1 {
                        format!("{l}   ({n} lines like it)")
                    } else {
                        l
                    },
                ));
            }
        }
        if !quotes.is_empty() {
            out.push(
                "The logs of the services involved have these lines at an error level:".into(),
            );
        }
    }
    // the places in the code
    let mut texts: Vec<String> = quotes.iter().map(|q| q.1.clone()).collect();
    if let Some(d) = d {
        texts.extend(d.likely.iter().cloned());
        texts.push(d.summary.clone());
    }
    for (_, _, _, l) in &errs {
        texts.push(l.clone());
    }
    texts.push(stack_text(dir));
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let code = places_of(&refs);
    (out, quotes, code)
}

// ------------------------------------------------------------------ how sure

/// The fingerprints of the run's repeats (`hydo repro <run dir>` writes them under
/// `repro-<time>/<n>/`): (same as the run's, all).
fn repeats(dir: &Path, fp: &str) -> (usize, usize) {
    let (mut same, mut all) = (0, 0);
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut ds: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    ds.sort();
    for d in ds.iter().filter(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("repro-"))
    }) {
        let Ok(inner) = std::fs::read_dir(d) else {
            continue;
        };
        for e in inner.flatten() {
            let Ok(t) = std::fs::read_to_string(e.path().join(hydo_results::RUN_DOC)) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&t) else {
                continue;
            };
            all += 1;
            if v.pointer("/fingerprints/fp").and_then(Value::as_str) == Some(fp) {
                same += 1;
            }
        }
    }
    (same, all)
}

fn sure(dir: &Path, run: &Run, shown: &str) -> String {
    let fp = &run.fingerprints.fp;
    let (same, all) = repeats(dir, fp);
    let replayed = run
        .diagnosis
        .as_ref()
        .is_some_and(|d| d.evidence_status == "collected");
    let mut s = if all == 0 {
        format!(
            "hydo ran it once. Its runs repeat exactly: `hydo repro {}` runs it again and \
             checks that it is the same, bit for bit.",
            quote(shown)
        )
    } else if same == all {
        format!(
            "hydo ran it {} times, and every run was the same, bit for bit.",
            all + 1
        )
    } else {
        format!(
            "hydo ran it {} times, and {} of the repeats differed from the first run: \
             look at `hydo repro {}`'s lines before you trust one run.",
            all + 1,
            all - same,
            quote(shown)
        )
    };
    if replayed {
        s.push_str(" hydo also replayed it to the moment it failed to read the services' state, and the replay took the same path.");
    }
    s
}

// ------------------------------------------------------------------ the account

/// The account of a failed run in `dir` (`shown`: the directory as the user named it). None for
/// a run that passed.
pub fn of_run(dir: &Path, run: &Run, shown: &str) -> Option<Account> {
    build(dir, run, shown, Context::default())
}

/// Where an account's run comes from when it is not a run directory: an exploration's run
/// (its consoles under `consoles/`), with the exploration's project, its own words of how sure
/// hydo is, and its replay command.
#[derive(Default)]
pub struct Context<'a> {
    pub files: RunFiles,
    pub project: Option<&'a Project>,
    pub sure: Option<String>,
    pub again: Option<String>,
    /// The command that opens the moment it failed; an exploration keeps no run directory.
    pub look: Option<Option<String>>,
    /// The failure's contrast runs; a run directory's own `contrasts.json` when None.
    pub contrasts: Option<crate::contrast::Contrasts>,
}

/// The account of a failed run (`dir` holds its files as `c.files` names them).
pub fn build(dir: &Path, run: &Run, shown: &str, c: Context) -> Option<Account> {
    if run.verdict.kind == "ok" {
        return None;
    }
    let image = run.image.as_ref().map(|i| i.path.as_str());
    let own;
    let pr = match c.project {
        Some(p) => p,
        None => {
            let evs = super::events_of(dir, run, &c.files);
            let notes: Vec<&str> = evs.iter().map(|e| e.text.as_str()).collect();
            own = story::project(dir, image, &notes);
            &own
        }
    };
    let what = story::what_of(run, pr);
    // a run that stopped before its checks (a service that did not start, a setup that failed)
    // keeps the diagnosis's words: it promised nothing yet
    if matches!(what, What::Error { .. } | What::ErrorLine { .. }) {
        return None;
    }
    let class = story::class_of(run, pr);
    let sched = Schedule::parse(&run.schedule).ok();
    let problem = advice::problem(&class, &what, &pr.system, sched.as_ref(), &pr.knobs);
    let recs = console_records(dir, run, &c.files);
    let promised = promised(run, pr, &what);
    let did = did(run, &recs, pr);
    let (mut instead, instead_quotes, ids) = instead(run, &recs, &what, pr);
    // a workload of numbered steps (`$HYDO_ACKED`): the item the check names among the steps
    // the app had confirmed (`key k:0`: `k:0` … `k:11`)
    if ids.is_empty() {
        if let What::Check { found: Some(f), .. } = &what {
            let evs = super::events_of(dir, run, &c.files);
            if let Some((a, _)) = story::acked(&evs) {
                if let Some(items) = story::items_of(f, &a) {
                    let first = recs.iter().find_map(|r| match r {
                        Rec::Fault { kind, .. } if kind.starts() => Some(*kind),
                        _ => None,
                    });
                    instead.push(format!(
                        "{} had confirmed {items}, {}, {}.",
                        sentence_start(&sys_name(pr)),
                        plural(a.len(), "step", "steps"),
                        match first {
                            Some(FaultKind::Cut) => "before the power cut",
                            Some(_) => "before the first fault",
                            None => "in this run",
                        }
                    ));
                }
            }
        }
    }
    let (mut cause, cause_quotes, code) = cause(dir, run, &recs, &ids, &what, pr);
    // Milestone 570 (tentative number): what the contrast runs measured, first; a measured
    // cause takes the place of the guess from the fault and the promise
    let again = c
        .again
        .clone()
        .unwrap_or_else(|| story::replay_command(pr, image, run.engine.as_ref(), &run.schedule));
    let mut contrast_lines: Vec<(String, String)> = Vec::new();
    if let Some(cs) = c
        .contrasts
        .clone()
        .or_else(|| crate::contrast::Contrasts::read(dir))
        .filter(|cs| cs.schedule == run.schedule)
    {
        // `0 lost` in a check's counts names no loss
        let shown_ids = instead.join(" ").to_lowercase().replace(" 0 lost", "");
        let lost = if ["never", "lost", "not there", "missing", "none of them"]
            .iter()
            .any(|w| shown_ids.contains(w))
        {
            ids.len().max(1)
        } else {
            0
        };
        let sys = sys_name(pr);
        let say = crate::contrast::Say {
            sys: &sys,
            lost,
            no_restart: matches!(what, What::NoRestart { .. }),
        };
        let w = crate::contrast::words(&cs, &say);
        let guess = fault_cause(&recs, &ids, &what, pr, run);
        let mut at = 0;
        if w.replaces_guess {
            if let Some(g) = &guess {
                if let Some(i) = cause.iter().position(|x| x == g) {
                    cause.remove(i);
                    at = i;
                }
            }
        } else if let Some(g) = &guess {
            at = cause.iter().position(|x| x == g).map_or(0, |i| i + 1);
        }
        let mut add: Vec<String> = w.cause.clone();
        add.extend(w.window.clone());
        for (k, x) in add.into_iter().enumerate() {
            cause.insert((at + k).min(cause.len()), x);
        }
        let quoted = format!("\"{}\"", run.schedule);
        contrast_lines = crate::contrast::listed(&cs, &|sched| {
            if again.contains(&quoted) {
                again.replace(&quoted, &format!("\"{sched}\""))
            } else {
                story::replay_command(pr, image, run.engine.as_ref(), sched)
            }
        });
    }
    if cause.is_empty() || problem.attention != Attention::Look {
        cause.insert(0, problem.why.clone());
    }
    let folder = pr.results_rel.clone().unwrap_or_else(|| shown.to_string());
    Some(Account {
        title: problem.title.clone(),
        promised,
        did,
        instead,
        instead_quotes,
        cause,
        cause_quotes,
        code,
        again,
        look: c
            .look
            .unwrap_or_else(|| Some(format!("hydo inspect start {} --at end", quote(&folder)))),
        contrasts: contrast_lines,
        sure: c.sure.unwrap_or_else(|| sure(dir, run, shown)),
    })
}

/// The label of the contrast runs' commands (Milestone 570, tentative number), after the replay.
pub const CONTRASTS: &str = "What hydo changed to find the cause";

/// The labels of the account's parts, in order.
pub const LABELS: [&str; 6] = [
    "What your app promised",
    "What hydo did",
    "What happened instead",
    "The likely cause",
    "See it again",
    "How sure",
];

/// The account in a terminal: the title, then each part under its label, sentences wrapped,
/// quoted lines and commands as they are.
pub fn text(a: &Account) -> String {
    let mut o = super::text::wrap_with(&a.title, "", "");
    o.push_str(&parts(a, ""));
    o
}

/// The account's parts without its title, each line after `indent` (an exploration's problem
/// indents its own).
pub fn parts(a: &Account, indent: &str) -> String {
    let body = format!("{indent}   ");
    let wrap = |t: &str| super::text::wrap_with(t, &body, &body);
    let mut o = String::new();
    let part = |o: &mut String, label: &str, ss: &[String]| {
        if ss.is_empty() {
            return;
        }
        o.push_str(&format!("\n{indent}{label}:\n"));
        for s in ss {
            o.push_str(&wrap(s));
        }
    };
    part(&mut o, LABELS[0], &a.promised);
    part(&mut o, LABELS[1], &a.did);
    part(&mut o, LABELS[2], &a.instead);
    for q in &a.instead_quotes {
        o.push_str(&format!("{body}  | {q}\n"));
    }
    part(&mut o, LABELS[3], &a.cause);
    for (s, q) in &a.cause_quotes {
        o.push_str(&format!("{body}  | {s}: {q}\n"));
    }
    if !a.code.is_empty() {
        o.push_str(&wrap(&format!(
            "The code: {}.",
            a.code
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    o.push_str(&format!("\n{indent}{}: {}\n", LABELS[4], a.again));
    if let Some(l) = &a.look {
        o.push_str(&format!(
            "{indent}Your system as it was when it failed: {l}\n"
        ));
    }
    if !a.contrasts.is_empty() {
        o.push_str(&format!("\n{indent}{}:\n", CONTRASTS));
        for (w, cmd) in &a.contrasts {
            o.push_str(&wrap(w));
            o.push_str(&format!("{body}  {cmd}\n"));
        }
    }
    o.push_str(&format!("\n{indent}{}:\n", LABELS[5]));
    o.push_str(&wrap(&a.sure));
    o
}

/// The account as one card of the web page.
pub fn html(a: &Account) -> String {
    let mut s = String::from("<div class=\"card account\">\n");
    let part = |s: &mut String, label: &str, ss: &[String]| {
        if ss.is_empty() {
            return;
        }
        s.push_str(&format!("<h3>{}</h3>\n", esc(label)));
        for x in ss {
            s.push_str(&format!("<p>{}</p>\n", md(x)));
        }
    };
    part(&mut s, LABELS[0], &a.promised);
    part(&mut s, LABELS[1], &a.did);
    part(&mut s, LABELS[2], &a.instead);
    if !a.instead_quotes.is_empty() {
        s.push_str(&format!(
            "<pre class=\"log\">{}</pre>\n",
            esc(&a.instead_quotes.join("\n"))
        ));
    }
    part(&mut s, LABELS[3], &a.cause);
    if !a.cause_quotes.is_empty() {
        let q: Vec<String> = a
            .cause_quotes
            .iter()
            .map(|(s, l)| format!("{s}: {l}"))
            .collect();
        s.push_str(&format!(
            "<pre class=\"log\">{}</pre>\n",
            esc(&q.join("\n"))
        ));
    }
    if !a.code.is_empty() {
        s.push_str(&format!(
            "<p>The code: {}.</p>\n",
            a.code
                .iter()
                .map(|c| code(c))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    s.push_str(&format!(
        "<h3>{}</h3>\n{}",
        esc(LABELS[4]),
        copy_block(&a.again)
    ));
    if let Some(l) = &a.look {
        s.push_str(&format!(
            "<p class=\"muted\">Opens your system as it was when it failed: {}</p>\n",
            code(l)
        ));
    }
    if !a.contrasts.is_empty() {
        s.push_str(&format!(
            "<h3>{}</h3>\n<ul class=\"contrasts\">\n",
            esc(CONTRASTS)
        ));
        for (w, cmd) in &a.contrasts {
            s.push_str(&format!("<li>{}<br>{}</li>\n", md(w), code(cmd)));
        }
        s.push_str("</ul>\n");
    }
    s.push_str(&format!(
        "<h3>{}</h3>\n<p>{}</p>\n</div>\n",
        esc(LABELS[5]),
        md(&a.sure)
    ));
    s
}

#[cfg(test)]
mod tests;
