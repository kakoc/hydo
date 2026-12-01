//! `hydo explain --why` (Milestone 412, docs/design/explain.md "Why: the first difference of
//! the system"): where a failing run and a passing run first part, said in plain words. Both
//! runs' events are aligned as `hydo inspect events` lists them (the commands hydo typed, the
//! faults, the agent's answers, the guest's lines, the checks, the recorded values), and four
//! places are named:
//!
//! 1. the first event of any kind that differs: where the two schedules' difference first acts;
//! 2. the first thing the system did differently, with hydo's own commands, notes and faults
//!    left out, and the answers to commands that only one run sent; then the same with the
//!    numbers in the events left out, so that a thing done only at another time does not count;
//! 3. each service's first log lines that differ in words, from the logs at each run's end;
//! 4. the threads' stacks at the stop of 2 in both runs (one replay of each run to that stop),
//!    and the recorded values whose histories first differ.
//!
//! Everything is read from the run directories or by replays that follow the recorded runs: the
//! recorded runs and their fingerprints do not change.

use crate::ctx::Ctx;
use crate::diff::{align, Op};
use crate::inspect::drive::{Conv, Recorded};
use crate::inspect::{session, stacks, timeline, values, Req, STACK_FRAMES};
use hydo_results::{
    DiffWhy, Inspect, StackThread, TimelineEvent, WhyLog, WhyPoint, WhyServiceThreads, WhyStacks,
    WhyValue,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

/// Shared events shown before a difference.
const CONTEXT: usize = 3;
/// Differing events shown on each side.
const SHOWN: usize = 4;
/// Differing log lines shown on each side, and shared lines before them.
const LOG_SHOWN: usize = 3;
const LOG_CONTEXT: usize = 2;
/// Lines of each log shown whose words the other log never has, by default
/// (`hydo explain --why --lines N`).
pub const LOG_ONLY: usize = 6;
/// A word names an object (a node, a stream, a queue) when it has a letter, at least this many
/// characters, and is in at most one line of each [`OBJECT_RARE`] lines of its log.
const OBJECT_LEN: usize = 3;
const OBJECT_RARE: usize = 4;
/// In a log cut at its start, the first lines are left out of those.
const LOG_CUT_SKIP: usize = 5;
/// The longest log line shown.
const LOG_WIDTH: usize = 240;
/// A log read at least this long was cut at its start (`diagnose::LOG_KEEP` is 64 KiB).
const LOG_CUT: usize = 60 * 1024;
/// Differing threads shown for each run, and frames for each thread.
const THREADS_SHOWN: usize = 10;
const FRAMES_SHOWN: usize = 6;
/// Recorded values shown.
const VALUES_SHOWN: usize = 8;

/// The kinds of events hydo's controller makes, not the system: left out of the system's
/// difference. Its notes (`workload steps 0..0 rc=0`) follow where the faults split the workload;
/// what the system answered is in the agent's events and the reports.
const CONTROLLER: [&str; 6] = ["command", "fault", "note", "snapshot", "engine", "preempt"];

/// One event of a run with what the alignment compares.
struct E {
    ev: TimelineEvent,
    /// The event without what only moves with time (stops, the engine's clock, command ids).
    key: String,
    /// For an answer of the agent: the key of the command it answers.
    answers: Option<String>,
    /// For a process's exit by a signal: the process's handle.
    signalled: Option<String>,
}

/// A line without its numbers (times, ids, counts, offsets) as `#`. Digits that end a word stay,
/// so that names such as `rabbit3`, `g1` or `s29` keep telling nodes and items apart.
pub fn words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev: Option<char> = None;
    let mut in_num = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            let named = !in_num && prev.is_some_and(|p| p.is_alphabetic());
            if named || (out.ends_with(|x: char| x.is_ascii_digit())) {
                out.push(c);
            } else if !in_num {
                out.push('#');
                in_num = true;
            }
        } else {
            in_num = false;
            out.push(c);
        }
        prev = Some(c);
    }
    out
}

/// A command as compared: its JSON without its id and nonce.
fn command_key(conv: &str, v: &Value) -> String {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        o.remove("id");
        o.remove("nonce");
    }
    format!("{conv}\tcommand\t{v}")
}

/// Every event of a run, in order, with its keys.
fn events(rec: &Recorded) -> Vec<E> {
    let sends: BTreeMap<&str, BTreeMap<u64, timeline::Sent>> = Conv::ALL
        .iter()
        .map(|c| (c.name(), timeline::sends(rec, *c)))
        .collect();
    timeline::events(rec)
        .into_iter()
        .map(|ev| {
            let d = ev.details.clone().unwrap_or(Value::Null);
            let key = if ev.kind == "command" {
                command_key(&ev.conversation, &d)
            } else if ev.text.starts_with("hydo-ob: command:") {
                // the controller's copy of the schedule differs whenever the schedules do
                format!("{}\tnote\thydo-ob: command:", ev.conversation)
            } else {
                format!("{}\t{}\t{}", ev.conversation, ev.kind, ev.text)
            };
            let id = match ev.kind.as_str() {
                "done" | "probe" => d.get("id").and_then(Value::as_u64),
                "refused" => d.get("re").and_then(Value::as_u64),
                _ => None,
            };
            let answers = id.and_then(|i| {
                sends
                    .get(ev.conversation.as_str())
                    .and_then(|m| m.get(&i))
                    .map(|s| command_key(&ev.conversation, &s.json))
            });
            let signalled = (ev.kind == "exit" && d.get("sig").is_some())
                .then(|| d.get("h").and_then(Value::as_str).map(str::to_string))
                .flatten();
            E {
                ev,
                key,
                answers,
                signalled,
            }
        })
        .collect()
}

/// Whether an event is the system's (not hydo's controller's own command, fault or note). The
/// assertions `fault.*` are the controller's records of its own faults (`fault.paused`), and the
/// guest's lines `hydo-ob: ...` are the notes of a controller that runs in the guest.
fn of_system(e: &E) -> bool {
    let own_fault = e.ev.kind == "assertion" && e.ev.text.starts_with("assert fault.");
    // an image whose controller runs in the guest prints its notes and faults as guest lines
    let own_note = e.ev.kind == "guest" && e.ev.text.starts_with("hydo-ob:");
    !(CONTROLLER.contains(&e.ev.kind.as_str()) || own_fault || own_note)
}

/// The keys of the commands that only one run sent, and the handles of the processes it alone
/// signalled (a kill of the schedule): their answers and exits are the schedule's doing.
fn one_sided(ops: &[Op], a: &[E], b: &[E]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut ka, mut kb) = (BTreeSet::new(), BTreeSet::new());
    let add = |e: &E, set: &mut BTreeSet<String>| {
        if e.ev.kind == "command" {
            set.insert(e.key.clone());
            let d = e.ev.details.as_ref();
            if d.and_then(|d| d.get("op")).and_then(Value::as_str) == Some("signal") {
                if let Some(h) = d.and_then(|d| d.get("h")).and_then(Value::as_str) {
                    set.insert(format!("signal\t{h}"));
                }
            }
        }
    };
    for op in ops {
        match op {
            Op::Del(i) => add(&a[*i], &mut ka),
            Op::Ins(j) => add(&b[*j], &mut kb),
            Op::Eq(..) => {}
        }
    }
    (ka, kb)
}

fn caused_by_schedule(e: &E, own: &BTreeSet<String>) -> bool {
    e.answers.as_ref().is_some_and(|k| own.contains(k))
        || e.signalled
            .as_ref()
            .is_some_and(|h| own.contains(&format!("signal\t{h}")))
}

/// The run's events as a person reads them in this report (no details).
fn shown(e: &TimelineEvent) -> TimelineEvent {
    TimelineEvent {
        details: None,
        ..e.clone()
    }
}

/// The step range of an event (`workload steps 1..3`).
fn step_of(rec: &Recorded, e: &TimelineEvent) -> Option<String> {
    let c = Conv::parse(&e.conversation)?;
    values::step_of(rec.transcript(c), c, e.stop)
}

/// The last fault or note of the controller before index `i` of `evs`.
fn after(evs: &[E], i: usize) -> Option<String> {
    evs[..i.min(evs.len())]
        .iter()
        .rev()
        .find(|e| {
            e.ev.kind == "fault"
                || (e.ev.kind == "note" && !e.ev.text.starts_with("hydo-ob: command:"))
        })
        .map(|e| e.ev.text.clone())
}

/// The first place where `ka` and `kb` (keys of `a[ia[..]]` and `b[ib[..]]`) part.
#[allow(clippy::too_many_arguments)]
fn first_place(
    ra: &Recorded,
    rb: &Recorded,
    a: &[E],
    b: &[E],
    ia: &[usize],
    ib: &[usize],
    ka: &[String],
    kb: &[String],
) -> Option<WhyPoint> {
    let sa: Vec<&str> = ka.iter().map(String::as_str).collect();
    let sb: Vec<&str> = kb.iter().map(String::as_str).collect();
    let ops = align(&sa, &sb);
    let start = ops.iter().position(|o| !matches!(o, Op::Eq(..)))?;
    let end = ops[start..]
        .iter()
        .position(|o| matches!(o, Op::Eq(..)))
        .map_or(ops.len(), |k| start + k);
    let (mut da, mut db) = (Vec::new(), Vec::new());
    for op in &ops[start..end] {
        match op {
            Op::Del(i) => da.push(ia[*i]),
            Op::Ins(j) => db.push(ib[*j]),
            Op::Eq(..) => {}
        }
    }
    let next = ops[end..].iter().find_map(|o| match o {
        Op::Eq(x, y) => Some((ia[*x], ib[*y])),
        _ => None,
    });
    let mut context: Vec<TimelineEvent> = ops[..start]
        .iter()
        .rev()
        .filter_map(|o| match o {
            Op::Eq(x, _) => Some(shown(&a[ia[*x]].ev)),
            _ => None,
        })
        .take(CONTEXT)
        .collect();
    context.reverse();
    let pa = da.first().copied().or(next.map(|n| n.0));
    let pb = db.first().copied().or(next.map(|n| n.1));
    let first = da
        .first()
        .map(|i| &a[*i].ev)
        .or_else(|| db.first().map(|j| &b[*j].ev))?;
    let (rec, evs, idx) = match da.first() {
        Some(i) => (ra, a, *i),
        None => (rb, b, db[0]),
    };
    Some(WhyPoint {
        service: first.service.clone(),
        step: step_of(rec, first),
        after: after(evs, idx),
        context,
        a: da.iter().take(SHOWN).map(|i| shown(&a[*i].ev)).collect(),
        b: db.iter().take(SHOWN).map(|j| shown(&b[*j].ev)).collect(),
        a_point: pa.and_then(|i| a[i].ev.point.clone()),
        b_point: pb.and_then(|j| b[j].ev.point.clone()),
    })
}

/// The last event both runs have at the same stop and engine clock, before anything differs.
fn same_until(ops: &[Op], a: &[E], b: &[E]) -> Option<TimelineEvent> {
    let mut last = None;
    for op in ops {
        match op {
            Op::Eq(x, y) if a[*x].ev.stop == b[*y].ev.stop && a[*x].ev.at == b[*y].ev.at => {
                last = Some(shown(&a[*x].ev));
            }
            _ => break,
        }
    }
    last.filter(|e| e.stop.is_some())
}

/// The places of [`DiffWhy`] that come from the two runs' events (no VM).
pub fn from_events(ra: &Recorded, rb: &Recorded) -> DiffWhy {
    let (a, b) = (events(ra), events(rb));
    let all_a: Vec<&str> = a.iter().map(|e| e.key.as_str()).collect();
    let all_b: Vec<&str> = b.iter().map(|e| e.key.as_str()).collect();
    let ops = align(&all_a, &all_b);
    let idx = |v: &[E]| (0..v.len()).collect::<Vec<usize>>();
    let keys = |v: &[E], ix: &[usize]| ix.iter().map(|i| v[*i].key.clone()).collect::<Vec<_>>();
    let first = first_place(
        ra,
        rb,
        &a,
        &b,
        &idx(&a),
        &idx(&b),
        &keys(&a, &idx(&a)),
        &keys(&b, &idx(&b)),
    );
    let (own_a, own_b) = one_sided(&ops, &a, &b);
    let sys = |v: &[E], own: &BTreeSet<String>| -> Vec<usize> {
        (0..v.len())
            .filter(|i| of_system(&v[*i]) && !caused_by_schedule(&v[*i], own))
            .collect()
    };
    let (sa, sb) = (sys(&a, &own_a), sys(&b, &own_b));
    let system = first_place(ra, rb, &a, &b, &sa, &sb, &keys(&a, &sa), &keys(&b, &sb));
    let wkeys = |v: &[E], ix: &[usize]| ix.iter().map(|i| words(&v[*i].key)).collect::<Vec<_>>();
    let system_words = first_place(ra, rb, &a, &b, &sa, &sb, &wkeys(&a, &sa), &wkeys(&b, &sb));
    DiffWhy {
        first,
        system,
        system_words,
        same_until: same_until(&ops, &a, &b),
        ..DiffWhy::default()
    }
}

// ---------------------------------------------------------------- the services' logs

/// The logs a run directory keeps (`logs/`), by what they are: each service's log with the log
/// it wrote before its last restart in front, then the workload's and its commands' output.
fn logs_of(dir: &Path) -> BTreeMap<String, (String, bool)> {
    let mut out: BTreeMap<String, (String, bool)> = BTreeMap::new();
    let Ok(rd) = std::fs::read_dir(dir.join(crate::inspect::diagnose::LOGS_DIR)) else {
        return out;
    };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".log").map(str::to_string))
        .collect();
    names.sort();
    let read = |n: &str| {
        std::fs::read_to_string(
            dir.join(crate::inspect::diagnose::LOGS_DIR)
                .join(format!("{n}.log")),
        )
        .unwrap_or_default()
    };
    for n in &names {
        if n.ends_with(".before-restart") {
            continue;
        }
        let what = if let Some(c) = n.strip_prefix("command.") {
            format!("the output of the command {c}")
        } else if n == "workload" {
            "the workload's output".to_string()
        } else {
            n.clone()
        };
        let mut text = String::new();
        let mut cut = false;
        let before = format!("{n}.before-restart");
        if names.contains(&before) {
            let t = read(&before);
            cut |= t.len() >= LOG_CUT;
            text.push_str(&t);
            if !text.ends_with('\n') && !text.is_empty() {
                text.push('\n');
            }
        }
        let t = read(n);
        cut |= t.len() >= LOG_CUT;
        text.push_str(&t);
        out.insert(what, (text, cut));
    }
    out
}

fn cut_line(s: &str) -> String {
    timeline::diff_cut(s, LOG_WIDTH)
}

/// The words of a log's lines that name objects: rare words with a letter ([`OBJECT_LEN`],
/// [`OBJECT_RARE`]), for each line of `f` (each line's words, numbers already replaced).
fn objects(f: &[String]) -> Vec<BTreeSet<&str>> {
    let mut lines_with: BTreeMap<&str, usize> = BTreeMap::new();
    let per_line: Vec<BTreeSet<&str>> = f
        .iter()
        .map(|l| {
            l.split(|c: char| c.is_whitespace() || "()[]{}<>,;:='\"".contains(c))
                .filter(|w| w.len() >= OBJECT_LEN && w.chars().any(|c| c.is_alphabetic()))
                .collect()
        })
        .collect();
    for set in &per_line {
        for w in set {
            *lines_with.entry(w).or_default() += 1;
        }
    }
    let most = (f.len() / OBJECT_RARE).max(1);
    per_line
        .into_iter()
        .map(|set| set.into_iter().filter(|w| lines_with[w] <= most).collect())
        .collect()
}

/// Of a log's lines whose words the other log never has (`cand`, indexes in log order), the
/// ones shown: all when there are at most `n`. Otherwise the first half of `n` in log order, and
/// the rest the lines that name the most objects the other log's own lines name (`other`: their
/// objects), earlier first; shown in log order (Milestone 421: on RabbitMQ the failing run's
/// own decision came after six other lines).
fn pick_only(
    cand: &[usize],
    mine: &[BTreeSet<&str>],
    other: &BTreeSet<&str>,
    n: usize,
) -> Vec<usize> {
    if cand.len() <= n {
        return cand.to_vec();
    }
    let first = n.div_ceil(2);
    let mut rest: Vec<(usize, usize)> = cand[first..]
        .iter()
        .map(|&i| (mine[i].iter().filter(|w| other.contains(*w)).count(), i))
        .filter(|(score, _)| *score > 0)
        .collect();
    rest.sort_by_key(|&(score, i)| (std::cmp::Reverse(score), i));
    let mut out: Vec<usize> = cand[..first].to_vec();
    out.extend(rest.iter().map(|&(_, i)| i));
    // fewer naming lines than room: the next lines in log order fill it
    for &i in &cand[first..] {
        if out.len() >= n {
            break;
        }
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out.truncate(n);
    out.sort_unstable();
    out
}

/// The first place where two logs differ in words, and the number of places; `lines`: the
/// lines of each log shown whose words the other log never has.
pub fn log_place(service: &str, a: &str, b: &str, cut: bool, lines: usize) -> Option<WhyLog> {
    let la: Vec<&str> = a.lines().filter(|l| !l.trim().is_empty()).collect();
    let lb: Vec<&str> = b.lines().filter(|l| !l.trim().is_empty()).collect();
    let fa: Vec<String> = la.iter().map(|l| words(l)).collect();
    let fb: Vec<String> = lb.iter().map(|l| words(l)).collect();
    let ops = align(
        &fa.iter().map(String::as_str).collect::<Vec<_>>(),
        &fb.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    // the places: runs of ops that are not shared
    let mut places: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < ops.len() {
        if matches!(ops[i], Op::Eq(..)) {
            i += 1;
            continue;
        }
        let s = i;
        while i < ops.len() && !matches!(ops[i], Op::Eq(..)) {
            i += 1;
        }
        places.push((s, i));
    }
    // a log read from its end starts at another line in each run: that first place is the cut
    if cut && places.first().is_some_and(|(s, _)| *s == 0) {
        places.remove(0);
    }
    let (s, e) = *places.first()?;
    let mut context: Vec<String> = ops[..s]
        .iter()
        .rev()
        .filter_map(|o| match o {
            Op::Eq(x, _) => Some(cut_line(la[*x])),
            _ => None,
        })
        .take(LOG_CONTEXT)
        .collect();
    context.reverse();
    let (mut da, mut db) = (Vec::new(), Vec::new());
    for op in &ops[s..e] {
        match op {
            Op::Del(x) => da.push(*x),
            Op::Ins(y) => db.push(*y),
            Op::Eq(..) => {}
        }
    }
    let next = ops[e..].iter().find_map(|o| match o {
        Op::Eq(x, y) => Some((*x, *y)),
        _ => None,
    });
    // the lines whose words the other log never has, first occurrence each
    let cand = |f: &[String], other: &[String]| -> Vec<usize> {
        let o: BTreeSet<&String> = other.iter().collect();
        let mut seen: BTreeSet<&String> = BTreeSet::new();
        let skip = if cut { LOG_CUT_SKIP } else { 0 };
        f.iter()
            .enumerate()
            .skip(skip)
            .filter(|(_, x)| !o.contains(x) && seen.insert(x))
            .map(|(i, _)| i)
            .collect()
    };
    let (ca, cb) = (cand(&fa, &fb), cand(&fb, &fa));
    let (oa, ob) = (objects(&fa), objects(&fb));
    let named = |c: &[usize], o: &[BTreeSet<&'_ str>]| -> BTreeSet<String> {
        c.iter()
            .flat_map(|&i| o[i].iter().map(|w| w.to_string()))
            .collect()
    };
    let (na, nb) = (named(&ca, &oa), named(&cb, &ob));
    let only = |l: &[&str], c: &[usize], o: &[BTreeSet<&str>], other: &BTreeSet<String>| {
        let other: BTreeSet<&str> = other.iter().map(String::as_str).collect();
        pick_only(c, o, &other, lines)
            .into_iter()
            .map(|i| cut_line(l[i]))
            .collect::<Vec<String>>()
    };
    Some(WhyLog {
        only_a: only(&la, &ca, &oa, &nb),
        only_b: only(&lb, &cb, &ob, &na),
        service: service.to_string(),
        context,
        a: da
            .iter()
            .take(LOG_SHOWN)
            .map(|x| cut_line(la[*x]))
            .collect(),
        b: db
            .iter()
            .take(LOG_SHOWN)
            .map(|y| cut_line(lb[*y]))
            .collect(),
        a_line: da
            .first()
            .copied()
            .or(next.map(|n| n.0))
            .map(|x| x as u64 + 1),
        b_line: db
            .first()
            .copied()
            .or(next.map(|n| n.1))
            .map(|y| y as u64 + 1),
        places: places.len() as u64,
    })
}

/// Each service's first log lines that differ in words; `lines` as for [`log_place`].
pub fn logs(a_dir: &Path, b_dir: &Path, lines: usize) -> Vec<WhyLog> {
    let (la, lb) = (logs_of(a_dir), logs_of(b_dir));
    let names: BTreeSet<&String> = la.keys().chain(lb.keys()).collect();
    let mut out: Vec<WhyLog> = Vec::new();
    for n in names {
        let empty = (String::new(), false);
        let (ta, ca) = la.get(n).unwrap_or(&empty);
        let (tb, cb) = lb.get(n).unwrap_or(&empty);
        if let Some(p) = log_place(n, ta, tb, *ca || *cb, lines) {
            out.push(p);
        }
    }
    // the services first, then the workload's output
    out.sort_by_key(|l| l.service.starts_with("the "));
    out
}

// ---------------------------------------------------------------- the stacks

/// What a thread is, for comparing two runs' threads: its program, name, state, system call and
/// functions (its ids and addresses differ between runs).
fn signature(t: &StackThread) -> String {
    let f = |fr: &[hydo_results::StackFrame]| {
        fr.iter()
            .map(|x| x.function.clone().unwrap_or_else(|| "?".into()))
            .collect::<Vec<_>>()
            .join(" < ")
    };
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}",
        t.service.as_deref().or(t.program.as_deref()).unwrap_or(""),
        t.comm,
        t.state,
        t.syscall.as_ref().map(|s| s.name.as_str()).unwrap_or(""),
        f(&t.user),
        f(&t.kernel[..t.kernel.len().min(3)]),
    )
}

/// The threads of `mine` whose signature `other` has fewer times.
pub fn differing(mine: &[StackThread], other: &[StackThread]) -> Vec<StackThread> {
    let mut left: BTreeMap<String, usize> = BTreeMap::new();
    for t in other {
        *left.entry(signature(t)).or_default() += 1;
    }
    let mut out = Vec::new();
    for t in mine {
        let s = signature(t);
        match left.get_mut(&s) {
            Some(n) if *n > 0 => *n -= 1,
            _ => {
                let mut t = t.clone();
                t.user.truncate(FRAMES_SHOWN);
                t.kernel.truncate(FRAMES_SHOWN.min(4));
                out.push(t);
            }
        }
    }
    // the services' threads first
    out.sort_by_key(|t| t.service.is_none());
    out
}

/// The services of `diff` that have no thread in `other`, with their number of threads, and the
/// other differing threads.
pub fn split_services(
    diff: Vec<StackThread>,
    other: &[StackThread],
) -> (Vec<WhyServiceThreads>, Vec<StackThread>) {
    let there: BTreeSet<&str> = other.iter().filter_map(|t| t.service.as_deref()).collect();
    let mut only: BTreeMap<String, u64> = BTreeMap::new();
    let mut rest = Vec::new();
    for t in diff {
        match t.service.as_deref() {
            Some(s) if !there.contains(s) => *only.entry(s.to_string()).or_default() += 1,
            _ => rest.push(t),
        }
    }
    (
        only.into_iter()
            .map(|(service, threads)| WhyServiceThreads { service, threads })
            .collect(),
        rest,
    )
}

/// The stacks of one run at one stop, by one replay to it.
fn read_stacks(ctx: &Ctx, dir: &Path, point: &str) -> Result<Vec<StackThread>, String> {
    let req = Req::Stacks(stacks::Opts {
        max_frames: STACK_FRAMES,
        ..stacks::Opts::default()
    });
    let answers =
        session::oneshot_many(ctx, dir, point, vec![req]).map_err(|p| p.message.clone())?;
    let v = answers
        .into_iter()
        .next()
        .ok_or_else(|| "the replay gave no answer".to_string())?;
    if v.get("type").and_then(Value::as_str) == Some("inspect-error") {
        return Err(v
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the stacks could not be read")
            .to_string());
    }
    let doc: Inspect = serde_json::from_value(v).map_err(|e| e.to_string())?;
    doc.stacks
        .map(|s| s.threads)
        .ok_or_else(|| "the answer has no stacks".to_string())
}

// ---------------------------------------------------------------- the recorded values

/// The recorded values whose histories first differ between the runs, when both runs have a
/// value history. None when neither has one.
fn values_of(ra: &Recorded, rb: &Recorded) -> Option<Result<Vec<WhyValue>, String>> {
    let pa = values::plan_of(ra, None).ok();
    let pb = values::plan_of(rb, None).ok();
    let ((_, pa), (_, pb)) = match (pa, pb) {
        (None, None) => return None,
        (Some(a), Some(b)) => (a, b),
        _ => return Some(Err("only one of the two runs has a value history".into())),
    };
    let ka = match values::keys(ra, &pa) {
        Ok((_, k)) => k,
        Err(p) => return Some(Err(p.message)),
    };
    let kb = match values::keys(rb, &pb) {
        Ok((_, k)) => k,
        Err(p) => return Some(Err(p.message)),
    };
    Some(Ok(value_places(&ka, &kb)))
}

/// For each key and name, the first call where the two histories differ.
pub fn value_places(ka: &[hydo_results::ValueKey], kb: &[hydo_results::ValueKey]) -> Vec<WhyValue> {
    let by_key = |ks: &[hydo_results::ValueKey]| -> BTreeMap<String, hydo_results::ValueKey> {
        ks.iter()
            .map(|k| (k.key.clone().unwrap_or_default(), k.clone()))
            .collect()
    };
    let (ma, mb) = (by_key(ka), by_key(kb));
    let keys: BTreeSet<&String> = ma.keys().chain(mb.keys()).collect();
    let mut out: Vec<(u64, WhyValue)> = Vec::new();
    for key in keys {
        let none = hydo_results::ValueKey::default();
        let (a, b) = (ma.get(key).unwrap_or(&none), mb.get(key).unwrap_or(&none));
        let names: BTreeSet<&String> = a.names.iter().chain(b.names.iter()).collect();
        for name in names {
            let n = a.points.len().max(b.points.len());
            for i in 0..n {
                let (pa, pb) = (a.points.get(i), b.points.get(i));
                let va = pa.and_then(|p| p.values.get(name));
                let vb = pb.and_then(|p| p.values.get(name));
                if va == vb {
                    continue;
                }
                let p = pa.or(pb).expect("one of the two has the point");
                let order = p
                    .point
                    .as_deref()
                    .and_then(|s| s.rsplit(':').next())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(u64::MAX);
                out.push((
                    order,
                    WhyValue {
                        key: key.clone(),
                        name: name.clone(),
                        a: va.cloned(),
                        b: vb.cloned(),
                        a_point: pa.and_then(|p| p.point.clone()),
                        b_point: pb.and_then(|p| p.point.clone()),
                        call: Some(format!("{} {}", values::short(&p.function), p.when)),
                    },
                ));
                break;
            }
        }
    }
    out.sort_by_key(|(o, _)| *o);
    out.into_iter().take(VALUES_SHOWN).map(|(_, v)| v).collect()
}

// ---------------------------------------------------------------- all of it

/// How long each part took, seconds.
#[derive(Default)]
pub struct Times {
    pub logs: f64,
    pub stacks: f64,
}

/// `hydo explain --why` for a failing run A and a passing run B (both run directories): the
/// logs are read by a replay of each run that has none, the stacks by a replay of each run to
/// the stop of the system's first difference.
/// `lines`: the lines of each log shown whose words the other log never has ([`LOG_ONLY`] by
/// default).
pub fn why(
    ctx: &Ctx,
    a_dir: &Path,
    b_dir: &Path,
    lines: usize,
    times: &mut Times,
) -> Result<DiffWhy, String> {
    let mut notes = Vec::new();
    let t0 = Instant::now();
    for (name, d) in [("A", a_dir), ("B", b_dir)] {
        match crate::inspect::diagnose::keep_evidence(ctx, d) {
            Ok(true) => println!(
                "hydo explain: read the services' logs of run {name} by a replay to its end"
            ),
            Ok(false) => {}
            Err(e) => notes.push(format!(
                "the services' logs of run {name} could not be read: {e}"
            )),
        }
    }
    times.logs = t0.elapsed().as_secs_f64();
    let ra = Recorded::load(a_dir).map_err(|p| p.message)?;
    let rb = Recorded::load(b_dir).map_err(|p| p.message)?;
    let mut w = from_events(&ra, &rb);
    w.logs = logs(a_dir, b_dir, lines);
    match values_of(&ra, &rb) {
        None => {}
        Some(Ok(v)) => w.values = v,
        Some(Err(e)) => notes.push(format!("the recorded values were not compared: {e}")),
    }
    // the stacks where the system first did something else
    let place = w
        .system_words
        .as_ref()
        .or(w.system.as_ref())
        .or(w.first.as_ref());
    let t1 = Instant::now();
    if let Some(p) = place {
        let mut read: Vec<(String, String, Result<Vec<StackThread>, String>)> = Vec::new();
        for (run, d, pt) in [("a", a_dir, &p.a_point), ("b", b_dir, &p.b_point)] {
            let Some(pt) = pt.clone() else { continue };
            println!(
                "hydo explain: reading every thread's stack at {pt} of run {run} (one replay)"
            );
            read.push((run.into(), pt.clone(), read_stacks(ctx, d, &pt)));
        }
        let threads = |r: &str| -> Vec<StackThread> {
            read.iter()
                .find(|(x, _, _)| x == r)
                .and_then(|(_, _, t)| t.as_ref().ok().cloned())
                .unwrap_or_default()
        };
        let (ta, tb) = (threads("a"), threads("b"));
        for (run, pt, r) in &read {
            let (mine, other) = if run == "a" { (&ta, &tb) } else { (&tb, &ta) };
            w.stacks.push(match r {
                Ok(t) => {
                    let (only_services, differing) = if other.is_empty() {
                        (Vec::new(), Vec::new())
                    } else {
                        split_services(differing(mine, other), other)
                    };
                    WhyStacks {
                        run: run.clone(),
                        point: pt.clone(),
                        threads: t.len() as u64,
                        differing,
                        only_services,
                        error: None,
                    }
                }
                Err(e) => WhyStacks {
                    run: run.clone(),
                    point: pt.clone(),
                    error: Some(e.clone()),
                    ..WhyStacks::default()
                },
            });
        }
    }
    times.stacks = t1.elapsed().as_secs_f64();
    w.notes = notes;
    Ok(w)
}

// ---------------------------------------------------------------- the text

fn ev_line(e: &TimelineEvent) -> String {
    let at = e.point.clone().unwrap_or_else(|| "the end".into());
    let who = e
        .service
        .as_ref()
        .map(|s| format!(" [{s}]"))
        .unwrap_or_default();
    format!("{at:<14} {:<9}{who} {}", e.kind, e.text)
}

fn place_text(s: &mut String, p: &WhyPoint) {
    let mut wh = Vec::new();
    if let Some(sv) = &p.service {
        wh.push(format!("service {sv}"));
    }
    if let Some(st) = &p.step {
        wh.push(st.clone());
    }
    match (&p.a_point, &p.b_point) {
        (Some(a), Some(b)) if a == b => wh.push(format!("stop {a} in both runs")),
        (Some(a), Some(b)) => wh.push(format!("stop {a} in A and {b} in B")),
        (Some(a), None) => wh.push(format!("stop {a} in A")),
        (None, Some(b)) => wh.push(format!("stop {b} in B")),
        (None, None) => {}
    }
    s.push_str(&format!("   Where: {}.\n", wh.join(", ")));
    if let Some(a) = &p.after {
        s.push_str(&format!("   After: {a}\n"));
    }
    for c in &p.context {
        s.push_str(&format!("     both   {}\n", ev_line(c)));
    }
    for e in &p.a {
        s.push_str(&format!("     only A {}\n", ev_line(e)));
    }
    for e in &p.b {
        s.push_str(&format!("     only B {}\n", ev_line(e)));
    }
}

fn thread_text(s: &mut String, t: &StackThread) {
    let who = t
        .service
        .clone()
        .or_else(|| t.program.clone())
        .unwrap_or_else(|| "-".into());
    let sc = t
        .syscall
        .as_ref()
        .filter(|x| !x.name.is_empty())
        .map(|x| format!(" in {}", x.name))
        .unwrap_or_default();
    let wait = t
        .waits_on
        .as_ref()
        .map(|w| format!(", waits on {w}"))
        .unwrap_or_default();
    s.push_str(&format!(
        "     {who}: thread {} ({}) {}{sc}{wait}\n",
        t.tid, t.comm, t.state
    ));
    for f in &t.user {
        let at = match (&f.file, f.line) {
            (Some(file), Some(l)) => format!(" ({file}:{l})"),
            (Some(file), None) => format!(" ({file})"),
            _ => String::new(),
        };
        s.push_str(&format!(
            "         {}{at}\n",
            f.function.clone().unwrap_or_else(|| f.pc.clone())
        ));
    }
    if t.user.is_empty() {
        for f in &t.kernel {
            s.push_str(&format!(
                "         kernel {}\n",
                f.function.clone().unwrap_or_else(|| f.pc.clone())
            ));
        }
    }
}

/// The report for people.
pub fn render(w: &DiffWhy) -> String {
    let mut s = String::from("Why the runs differ (hydo explain --why)\n");
    s.push_str(
        "A is the failing run and B the run it is compared with, a passing one unless you gave \
         another. A stop is a point of the run that hydo can \
         replay to (hydo inspect start <run dir> --at <stop>).\n\n",
    );
    match &w.first {
        None => s.push_str("1. The two runs have the same events.\n"),
        Some(p) => {
            s.push_str(
                "1. Where the two schedules' difference first acts (often the fault itself):\n",
            );
            place_text(&mut s, p);
        }
    }
    s.push('\n');
    match (&w.system, &w.system_words) {
        (None, _) => s.push_str(
            "2. The system did nothing differently in the events hydo records: no service, \
             command answer, guest line or check differs beyond the schedule's own actions.\n",
        ),
        (Some(p), words) => {
            s.push_str(
                "2. The first thing the system did differently (hydo's own commands and faults \
                 left out, and the answers to commands only one run sent):\n",
            );
            place_text(&mut s, p);
            match words {
                Some(q) if q != p => {
                    s.push_str(
                        "   With the numbers left out (times, ids, counts), so that a thing done \
                         only at another time does not count:\n",
                    );
                    place_text(&mut s, q);
                }
                Some(_) => {}
                None => s.push_str(
                    "   With the numbers left out (times, ids, counts) the system did the same \
                     things: the runs differ only in when.\n",
                ),
            }
        }
    }
    s.push('\n');
    match &w.same_until {
        Some(e) => s.push_str(&format!(
            "3. The two runs are the same run, at the same stops and the same engine clock, up \
             to {}: {}\n",
            e.point.clone().unwrap_or_default(),
            e.text
        )),
        None => s.push_str("3. The two runs part from their first stop.\n"),
    }
    s.push('\n');
    let unread = w.notes.iter().any(|n| n.contains("logs of run"));
    if w.logs.is_empty() && unread {
        s.push_str("4. The services' logs were not compared: see the notes at the end.\n");
    } else if w.logs.is_empty() {
        s.push_str("4. The services' logs at the end of the runs do not differ in words.\n");
    } else {
        s.push_str(
            "4. Where each log first differs in words (the logs at the end of each run, numbers \
             such as times left out):\n",
        );
        for l in &w.logs {
            let line = |x: Option<u64>| x.map(|n| n.to_string()).unwrap_or_else(|| "-".into());
            s.push_str(&format!(
                "   {}: line {} in A, line {} in B ({} {} differ)\n",
                l.service,
                line(l.a_line),
                line(l.b_line),
                l.places,
                if l.places == 1 { "place" } else { "places" }
            ));
            for c in &l.context {
                s.push_str(&format!("     both   {c}\n"));
            }
            for c in &l.a {
                s.push_str(&format!("     only A {c}\n"));
            }
            for c in &l.b {
                s.push_str(&format!("     only B {c}\n"));
            }
            if !l.only_a.is_empty() || !l.only_b.is_empty() {
                s.push_str("     Lines that the other run's log never has:\n");
                for c in &l.only_a {
                    s.push_str(&format!("     only A {c}\n"));
                }
                for c in &l.only_b {
                    s.push_str(&format!("     only B {c}\n"));
                }
            }
        }
    }
    s.push('\n');
    if w.stacks.is_empty() {
        s.push_str("5. No stacks were read.\n");
    } else {
        s.push_str("5. The threads at that stop that the other run does not have there:\n");
        for st in &w.stacks {
            let run = st.run.to_uppercase();
            match &st.error {
                Some(e) => s.push_str(&format!(
                    "   run {run} at {}: the stacks could not be read: {e}\n",
                    st.point
                )),
                None if st.differing.is_empty() && st.only_services.is_empty() => {
                    s.push_str(&format!(
                        "   run {run} at {}: {} threads, each also in the other run.\n",
                        st.point, st.threads
                    ))
                }
                None => {
                    s.push_str(&format!(
                        "   run {run} at {}: {} threads in all.\n",
                        st.point, st.threads
                    ));
                    for o in &st.only_services {
                        s.push_str(&format!(
                            "     {}: {} threads here, and no thread in the other run at its \
                             stop (its process is not running there).\n",
                            o.service, o.threads
                        ));
                    }
                    if !st.differing.is_empty() {
                        s.push_str(&format!(
                            "     {} threads that the other run does not have:\n",
                            st.differing.len()
                        ));
                    }
                    for t in st.differing.iter().take(THREADS_SHOWN) {
                        thread_text(&mut s, t);
                    }
                    if st.differing.len() > THREADS_SHOWN {
                        s.push_str(&format!(
                            "     and {} more (diff.json \"why\")\n",
                            st.differing.len() - THREADS_SHOWN
                        ));
                    }
                }
            }
        }
    }
    if !w.values.is_empty() {
        s.push_str("\n6. The recorded values whose histories first differ:\n");
        for v in &w.values {
            let val = |x: &Option<String>| x.clone().unwrap_or_else(|| "(no such call)".into());
            s.push_str(&format!(
                "   {} {}{}: A {} at {}, B {} at {}\n",
                v.key,
                v.name,
                v.call
                    .as_ref()
                    .map(|c| format!(" in {c}"))
                    .unwrap_or_default(),
                val(&v.a),
                v.a_point.clone().unwrap_or_else(|| "-".into()),
                val(&v.b),
                v.b_point.clone().unwrap_or_else(|| "-".into()),
            ));
        }
    }
    for n in &w.notes {
        s.push_str(&format!("\nNote: {n}\n"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_results::{StackFrame, StackSyscall, ValueKey, ValuePoint};

    /// A copy of the power-cut fixture (an hvx run of Redis) with `edit` applied to its
    /// transcript and its console.
    fn copy_of_cut(name: &str, edit: impl Fn(&str) -> String) -> std::path::PathBuf {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inspect/cut");
        let d = std::env::temp_dir().join(format!("hydo-why-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for e in std::fs::read_dir(&src).unwrap().flatten() {
            let t = std::fs::read_to_string(e.path()).unwrap();
            let n = e.file_name().to_string_lossy().into_owned();
            let t = if n == "control.jsonl" || n == "one.log" {
                edit(&t)
            } else {
                t
            };
            std::fs::write(d.join(n), t).unwrap();
        }
        d
    }

    fn drop_lines(t: &str, pat: &str) -> String {
        t.lines()
            .filter(|l| !l.contains(pat))
            .map(|l| format!("{l}\n"))
            .collect()
    }

    #[test]
    fn the_schedule_s_own_fault_is_not_the_system_s_difference() {
        let a = copy_of_cut("a", |t| t.to_string());
        let rec = |d: &Path| Recorded::load(d).unwrap();
        let same = from_events(&rec(&a), &rec(&a));
        assert!(same.first.is_none() && same.system.is_none());
        // B without the power cut's note: only hydo's controller differs
        let b = copy_of_cut("b", |t| drop_lines(t, "POWER CUT"));
        let w = from_events(&rec(&a), &rec(&b));
        let f = w.first.as_ref().unwrap();
        assert_eq!(f.a[0].kind, "fault");
        assert!(f.a[0].text.contains("POWER CUT"), "{:?}", f.a);
        assert_eq!(f.a_point.as_deref(), Some("run:23170"));
        assert!(w.system.is_none(), "{:?}", w.system);
        // B whose workload acknowledged another write: the system's difference, in numbers only
        let c = copy_of_cut("c", |t| {
            t.replace(
                "acked: 0 1 2 3 4 5 6 7 8 9 10 11 ",
                "acked: 0 1 2 3 4 5 6 7 8 9 10 12 ",
            )
        });
        let w = from_events(&rec(&a), &rec(&c));
        let s = w.system.as_ref().unwrap();
        assert_eq!(s.a[0].text, "hydo-explore-acked: 0 1 2 3 4 5 6 7 8 9 10 11");
        assert_eq!(s.b[0].text, "hydo-explore-acked: 0 1 2 3 4 5 6 7 8 9 10 12");
        assert!(s.after.as_deref().unwrap().contains("workload steps 0..11"));
        assert!(w.system_words.is_none(), "{:?}", w.system_words);
        assert!(render(&w).contains("the runs differ only in when"));
        // one write fewer is a difference in words too
        let e = copy_of_cut("e", |t| {
            t.replace(
                "acked: 0 1 2 3 4 5 6 7 8 9 10 11 ",
                "acked: 0 1 2 3 4 5 6 7 8 9 10 ",
            )
        });
        let w = from_events(&rec(&a), &rec(&e));
        assert_eq!(
            w.system_words.as_ref().unwrap().b[0].text,
            "hydo-explore-acked: 0 1 2 3 4 5 6 7 8 9 10"
        );
        for d in [a, b, c, e] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_log_differs_in_words_not_in_times() {
        let a = "10:00:01 start\n10:00:02 node b down\n10:00:03 started writer on c in 2\n";
        let b = "10:00:01 start\n10:00:05 node b down\n10:00:09 started writer on a in 2\n";
        let p = log_place("rabbit3", a, b, false, LOG_ONLY).unwrap();
        assert_eq!(p.a_line, Some(3));
        assert_eq!(p.b_line, Some(3));
        assert_eq!(p.a, ["10:00:03 started writer on c in 2"]);
        assert_eq!(p.b, ["10:00:09 started writer on a in 2"]);
        assert_eq!(p.context, ["10:00:01 start", "10:00:02 node b down"]);
        assert_eq!(p.places, 1);
        assert!(log_place(
            "x",
            a,
            "10:00:07 start\n10:00:08 node b down\n10:00:09 started writer on c in 2\n",
            false,
            LOG_ONLY
        )
        .is_none());
    }

    #[test]
    fn numbers_go_and_names_stay() {
        assert_eq!(
            words("2026-11-26 00:01:05.883302+00:00 [info] <0.1286.0> started writer __s_17956 on rabbit@rabbit3 in 2"),
            "#-#-# #:#:#.#+#:# [info] <#.#.#> started writer __s_# on rabbit@rabbit3 in #"
        );
        assert_eq!(words("s29 g1 x 10.89.0.13:5672"), "s29 g1 x #.#.#.#:#");
        let a = "1 started writer on rabbit@rabbit3 in 2\n2 ok\n";
        let b = "1 started writer on rabbit@rabbit2 in 2\n2 ok\n";
        let p = log_place("rabbit3", a, b, false, LOG_ONLY).unwrap();
        assert_eq!(p.only_a, ["1 started writer on rabbit@rabbit3 in 2"]);
        assert_eq!(p.only_b, ["1 started writer on rabbit@rabbit2 in 2"]);
    }

    /// `rabbit3`'s log in RabbitMQ's runs of Milestone 412 (A fails, B passes), with the lines
    /// that run's part 4 quoted: the failing run's own decision, the stream's writer on
    /// `rabbit3`, comes after more than six lines that run B never logged.
    fn rabbit3_logs() -> (String, String) {
        let t = |s: &str, m: &str| format!("2026-11-26 00:01:{s}+00:00 [info] <0.1286.0> {m}\n");
        let shared = t("00.100000", "rabbit_stream_coordinator: started")
            + &t("00.200000", "Ra: starting system coordination");
        let a = shared.clone()
            + &t("05.100000", "node rabbit@rabbit2 down: connection_closed")
            + &t("05.200000", "dets: file \".../quorum/rabbit@rabbit2/meta.dets\" not properly closed, repairing ...")
            + &t("05.300000", "Mirrored supervisor: unknown child rabbit_mgmt_db_handler")
            + &t("05.400000", "Keeping rabbit@rabbit1 listeners: the node is already back")
            + &t("05.500000", "Autoheal: aborting, rabbit@rabbit2 down")
            + &t("05.600000", "Waiting for Mnesia tables for 30000 ms, 9 retries left")
            + &t("05.700000", "Successfully synced tables from a peer")
            + &t("05.883302", "rabbit_stream_coordinator: started writer __s_1795651224285559000 on rabbit@rabbit3 in 2")
            + &t("06.000000", "Running boot step empty_db_check defined by app rabbit");
        let b = shared
            + &t("05.883302", "rabbit_stream_coordinator: started writer __s_1795651224285559000 on rabbit@rabbit2 in 2")
            + &t("06.000000", "Running boot step empty_db_check defined by app rabbit");
        (a, b)
    }

    #[test]
    fn the_failing_run_s_own_decision_is_among_its_lines() {
        let (a, b) = rabbit3_logs();
        let writer = |l: &[String], node: &str| {
            l.iter().any(|x| {
                x.ends_with(&format!(
                    "started writer __s_1795651224285559000 on rabbit@{node} in 2"
                ))
            })
        };
        let p = log_place("rabbit3", &a, &b, false, LOG_ONLY).unwrap();
        assert_eq!(p.only_a.len(), LOG_ONLY);
        // the first lines in log order, then the line that names what run B's own line names
        assert!(p.only_a[0].ends_with("node rabbit@rabbit2 down: connection_closed"));
        assert!(writer(&p.only_a, "rabbit3"), "{:#?}", p.only_a);
        assert!(writer(&p.only_b, "rabbit2"), "{:#?}", p.only_b);
        // shown in log order: the writer's line is the last of them
        assert!(writer(&p.only_a[LOG_ONLY - 1..], "rabbit3"));
        // more lines: every line only run A has, in log order
        let q = log_place("rabbit3", &a, &b, false, 20).unwrap();
        assert_eq!(q.only_a.len(), 8);
        assert!(writer(&q.only_a[7..], "rabbit3"));
        // one line: the first
        let r = log_place("rabbit3", &a, &b, false, 1).unwrap();
        assert_eq!(r.only_a.len(), 1);
        assert!(r.only_a[0].ends_with("connection_closed"));
        // the other parts of the place do not change with the number of lines
        assert_eq!(
            (p.a, p.b, p.context, p.places),
            (q.a, q.b, q.context, q.places)
        );
    }

    #[test]
    fn a_log_with_few_lines_of_its_own_shows_them_all_in_order() {
        let a = "1 start\n2 x on n1\n3 y on n1\n4 end\n";
        let b = "1 start\n2 z on n2\n4 end\n";
        let p = log_place("s", a, b, false, LOG_ONLY).unwrap();
        assert_eq!(p.only_a, ["2 x on n1", "3 y on n1"]);
        assert_eq!(p.only_b, ["2 z on n2"]);
    }

    #[test]
    fn the_start_of_a_cut_log_is_not_a_difference() {
        let a = "x 1\ny 2\nz 3\nend 4\n";
        let b = "y 2\nz 3\nend 4\nonly b\n";
        let p = log_place("s", a, b, true, LOG_ONLY).unwrap();
        assert_eq!(p.b, ["only b"]);
        assert_eq!(p.places, 1);
        let q = log_place("s", a, b, false, LOG_ONLY).unwrap();
        assert_eq!(q.a, ["x 1"]);
        assert_eq!(q.places, 2);
    }

    fn thread(tid: u64, comm: &str, f: &[&str]) -> StackThread {
        StackThread {
            pid: 1,
            tid,
            comm: comm.into(),
            service: Some("svc".into()),
            state: "sleeping".into(),
            syscall: Some(StackSyscall {
                nr: 202,
                name: "futex".into(),
                args: vec![],
            }),
            user: f
                .iter()
                .map(|x| StackFrame {
                    pc: "0x1".into(),
                    function: Some(x.to_string()),
                    how: "cfi".into(),
                    ..StackFrame::default()
                })
                .collect(),
            ..StackThread::default()
        }
    }

    #[test]
    fn threads_differ_by_what_they_do_not_by_their_ids() {
        let a = vec![
            thread(10, "worker", &["wait", "run"]),
            thread(11, "worker", &["wait", "run"]),
            thread(12, "flush", &["fsync", "flush_loop"]),
        ];
        let b = vec![
            thread(20, "worker", &["wait", "run"]),
            thread(21, "worker", &["wait", "run"]),
            thread(22, "flush", &["sleep", "flush_loop"]),
        ];
        let d = differing(&a, &b);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].tid, 12);
        assert_eq!(differing(&b, &a)[0].tid, 22);
        assert!(differing(&a[..2], &b[..2]).is_empty());
        let mut c = thread(30, "beam", &["main"]);
        c.service = Some("rabbit2".into());
        let (only, rest) = split_services(differing(&[a[2].clone(), c], &b), &b);
        assert_eq!(only.len(), 1);
        assert_eq!((only[0].service.as_str(), only[0].threads), ("rabbit2", 1));
        assert_eq!(rest.len(), 1);
    }

    fn key(k: &str, vals: &[(&str, &str)]) -> ValueKey {
        ValueKey {
            key: Some(k.into()),
            names: vec!["limit".into()],
            points: vals
                .iter()
                .map(|(pt, v)| ValuePoint {
                    function: "blnk.applyOverdraft".into(),
                    when: "entry".into(),
                    point: Some(pt.to_string()),
                    values: [("limit".to_string(), v.to_string())].into(),
                    ..ValuePoint::default()
                })
                .collect(),
            ..ValueKey::default()
        }
    }

    #[test]
    fn a_value_history_differs_at_its_first_differing_call() {
        let a = [key("b1", &[("run:10", "50.0"), ("run:20", "0.0")])];
        let b = [key("b1", &[("run:10", "50.0"), ("run:22", "50.0")])];
        let v = value_places(&a, &b);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].a.as_deref(), Some("0.0"));
        assert_eq!(v[0].b.as_deref(), Some("50.0"));
        assert_eq!(v[0].a_point.as_deref(), Some("run:20"));
        assert_eq!(v[0].call.as_deref(), Some("blnk.applyOverdraft entry"));
        assert!(value_places(&a, &a).is_empty());
    }
}
