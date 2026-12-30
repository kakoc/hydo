//! Milestone 571 (tentative number): the consistency checker of an app's own HTTP API, the check
//! `type: api-consistency` (design: docs/design/api-consistency.md).
//!
//! `hydo-drive api` records what several concurrent clients sent to the API and what they got
//! back: creates, updates, reads of one object, lists and deletes of a few objects, each value
//! unique. `hydo-drive api-final` reads every object and the list once more after the faults
//! heal (process `final`). The checker judges each object on its own, with direct rules over the
//! positions of the records, and without a search over orders:
//!
//! - `fresh-reads`: a read never returns an older value than a write that was acknowledged
//!   before the read began (a stale read from a cache or a replica), and never "no object" after
//!   an acknowledged create or update.
//! - `monotonic-reads`: a read never returns an older value than a read that ended before it
//!   began (reads go back in time).
//! - `deletes-stay`: a deleted object never comes back once its delete was acknowledged.
//! - `no-lost-updates`: when the app claims versions (its updates name the version they read,
//!   `if=<version>`), two updates that named the same version are never both acknowledged.
//! - `list-agrees`: after the faults heal, the list shows each object that a read of it finds,
//!   with the same value, and no deleted object.
//!
//! The rules are sound for an API that claims that each object behaves as one copy (a
//! linearizable register): a write that took effect earlier than another in real time is older,
//! and a read can see neither a value older than what was acknowledged before it began nor one
//! older than what an earlier read saw. Unknown outcomes (a timeout, a 5xx) may take effect at
//! any later time or never, so they make no finding. Failed requests (a 4xx) had no effect.
//!
//! Records (`hydo guide api-consistency` has the full layout):
//!
//! ```text
//! HYDO-HIST api.r0 4.1 invoke 41200000000 update r0-4o1 hydo-r0-4o1-c1w3 if=7
//! HYDO-HIST api.r0 4.1 ok 41260000000 update r0-4o1 hydo-r0-4o1-c1w3@8 if=7
//! HYDO-HIST api.r0 4.2 invoke 41270000000 get r0-4o1
//! HYDO-HIST api.r0 4.2 ok 41300000000 get r0-4o1 hydo-r0-4o1-c2w1@6
//! HYDO-HIST api.r0 final ok 99100000000 list r0-4o0=hydo-r0-4o0-c0w0 r0-4o1=hydo-r0-4o1-c1w3
//! ```

use crate::events::{Events, Op, Status};
use crate::py::{Crash, PyVal};
use crate::register::pdec;
use crate::{CheckResult, Outcome};
use std::collections::BTreeMap;

/// The check's type name.
pub const TYPE: &str = "api-consistency";

/// The properties, each reported as `<id>.<property>`.
pub const PROPS: [&str; 5] = [
    "fresh-reads",
    "monotonic-reads",
    "deletes-stay",
    "no-lost-updates",
    "list-agrees",
];

/// What each property promises, in words (the assertion's message).
pub fn promise(prop: &str) -> &'static str {
    match prop {
        "fresh-reads" => {
            "a read returns the newest value acknowledged before it began, or a newer one"
        }
        "monotonic-reads" => {
            "a read never returns an older value than a read that ended before it began"
        }
        "deletes-stay" => "a deleted object never comes back",
        "no-lost-updates" => "two updates that name the same version are never both acknowledged",
        _ => "after the faults heal, the list agrees with the reads of single objects",
    }
}

const NEVER: i64 = i64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WKind {
    Initial,
    Create,
    Update,
    Delete,
}

/// A write of one object: a create, an update, a delete, or the state before the history.
#[derive(Debug, Clone)]
struct W {
    op: Option<usize>,
    kind: WKind,
    call: i64,
    ret: i64,
    /// None: the object does not exist after this write.
    val: Option<String>,
    status: Status,
}

/// A read of one object: a `get`, or (in the final phase) an entry of the list.
#[derive(Debug, Clone)]
struct R {
    op: usize,
    call: i64,
    ret: i64,
    val: Option<String>,
    fin: bool,
}

/// A finding: the property, one sentence, and the operations it names (in history order).
#[derive(Debug, Clone)]
struct Finding {
    prop: &'static str,
    at: i64,
    summary: String,
    ops: Vec<usize>,
}

/// One value token: the value and the version after its last `@` (both percent-decoded); `nil`
/// is no object.
fn val_ver(tok: &str) -> (Option<String>, Option<String>) {
    if tok == "nil" {
        return (None, None);
    }
    match tok.rsplit_once('@') {
        Some((v, ver)) if !ver.is_empty() => (Some(pdec(v)), Some(pdec(ver))),
        _ => (Some(pdec(tok)), None),
    }
}

fn if_of(args: &[String]) -> Option<String> {
    args.iter()
        .find_map(|a| a.strip_prefix("if="))
        .map(pdec)
        .filter(|v| !v.is_empty())
}

fn pos(o: &Op) -> (i64, i64) {
    (o.call as i64, o.ret.map(|r| r as i64).unwrap_or(NEVER))
}

fn is_final(o: &Op) -> bool {
    o.proc_.starts_with("final")
}

/// The words of one operation for a finding: `update of r0-4o1 to hydo-... by client 4.1
/// (t=41.20-41.26s, ok)`.
fn op_words(o: &Op, ev: &Events) -> Result<String, Crash> {
    let obj = o.inv.first().map(|s| pdec(s)).unwrap_or_default();
    let what = match o.f.as_str() {
        "get" => {
            let got = o
                .args()
                .get(1)
                .filter(|_| o.status == Status::Ok)
                .map(|t| match val_ver(t) {
                    (None, _) => " found no object".to_string(),
                    (Some(v), None) => format!(" returned {v}"),
                    (Some(v), Some(ver)) => format!(" returned {v} (version {ver})"),
                })
                .unwrap_or_default();
            format!("read of {obj}{got}")
        }
        "create" | "update" => {
            let v = o
                .inv
                .get(1)
                .map(|t| val_ver(t).0.unwrap_or_default())
                .unwrap_or_default();
            let named = if_of(o.args())
                .map(|x| format!(" naming version {x}"))
                .unwrap_or_default();
            let got = o
                .args()
                .get(1)
                .filter(|_| o.status == Status::Ok)
                .and_then(|t| val_ver(t).1)
                .map(|x| format!(", answered with version {x}"))
                .unwrap_or_default();
            format!("{} of {obj} to {v}{named}{got}", o.f)
        }
        "delete" => format!("delete of {obj}"),
        "list" => "list".to_string(),
        f => format!("{f} of {obj}"),
    };
    let who = if is_final(o) {
        "the read-back after the faults".to_string()
    } else {
        format!("client {}", o.proc_)
    };
    Ok(format!(
        "{what} by {who} ({}, {})",
        o.where_(ev)?,
        o.status.words()
    ))
}

/// The objects' writes and reads, from the operations of one history.
struct Objects {
    writes: BTreeMap<String, Vec<W>>,
    reads: BTreeMap<String, Vec<R>>,
    /// The last list of the final phase: object -> value (None: listed, value not shown).
    final_list: Option<(usize, BTreeMap<String, Option<String>>)>,
    /// Whether any record carries a version (the app claims versions).
    versioned: bool,
}

fn objects(ops: &[Op]) -> Objects {
    let mut o = Objects {
        writes: BTreeMap::new(),
        reads: BTreeMap::new(),
        final_list: None,
        versioned: false,
    };
    let initial = W {
        op: None,
        kind: WKind::Initial,
        call: -2,
        ret: -1,
        val: None,
        status: Status::Ok,
    };
    for (i, op) in ops.iter().enumerate() {
        let (call, ret) = pos(op);
        if op.f == "list" {
            if op.status == Status::Ok && is_final(op) {
                let mut m = BTreeMap::new();
                for a in op.args() {
                    if let Some((k, v)) = a.split_once('=') {
                        let val = if v == "?" { None } else { val_ver(v).0 };
                        m.insert(pdec(k), val);
                    }
                }
                o.final_list = Some((i, m));
            }
            continue;
        }
        let Some(obj) = op.inv.first().map(|s| pdec(s)) else {
            continue;
        };
        let ws = o
            .writes
            .entry(obj.clone())
            .or_insert_with(|| vec![initial.clone()]);
        match op.f.as_str() {
            "create" | "update" | "delete" => {
                // a failed write had no effect
                if op.status == Status::Fail {
                    continue;
                }
                let kind = match op.f.as_str() {
                    "create" => WKind::Create,
                    "update" => WKind::Update,
                    _ => WKind::Delete,
                };
                let val = if kind == WKind::Delete {
                    None
                } else {
                    match op.inv.get(1) {
                        Some(t) => val_ver(t).0,
                        None => continue,
                    }
                };
                if if_of(op.args()).is_some()
                    || op.args().get(1).is_some_and(|t| val_ver(t).1.is_some())
                {
                    o.versioned = true;
                }
                // an unknown outcome may take effect at any later time, or never
                let ret = if op.status == Status::Ok { ret } else { NEVER };
                ws.push(W {
                    op: Some(i),
                    kind,
                    call,
                    ret,
                    val,
                    status: op.status,
                });
            }
            "get" if op.status == Status::Ok => {
                let Some(t) = op.args().get(1) else {
                    continue;
                };
                let (val, ver) = val_ver(t);
                if ver.is_some() {
                    o.versioned = true;
                }
                o.reads.entry(obj).or_default().push(R {
                    op: i,
                    call,
                    ret,
                    val,
                    fin: is_final(op),
                });
            }
            _ => {}
        }
    }
    o
}

/// The write whose value a read returned; for "no object", the latest delete that may precede
/// the read, else the state before the history. None: a value that no write of this object
/// sent, or one that several writes sent.
fn writer(ws: &[W], r: &R) -> Option<usize> {
    match &r.val {
        Some(v) => {
            let mut it = ws
                .iter()
                .enumerate()
                .filter(|(_, w)| w.val.as_deref() == Some(v.as_str()));
            let first = it.next()?.0;
            it.next().is_none().then_some(first)
        }
        None => Some(
            ws.iter()
                .enumerate()
                .filter(|(_, w)| w.kind == WKind::Delete && w.call < r.ret)
                .max_by_key(|(_, w)| w.ret)
                .map(|(k, _)| k)
                .unwrap_or(0),
        ),
    }
}

/// The checker's findings over one history's operations, and the counts of what it judged.
struct Judged {
    findings: Vec<Finding>,
    reads: usize,
    objects: usize,
    updates_versioned: usize,
    listed: usize,
    versioned: bool,
    unknown_values: usize,
    list_note: Option<String>,
}

fn judge(ops: &[Op]) -> Judged {
    let o = objects(ops);
    let mut findings = Vec::new();
    let mut reads = 0usize;
    let mut unknown_values = 0usize;
    let empty: Vec<R> = Vec::new();
    for (obj, ws) in &o.writes {
        let rs = o.reads.get(obj).unwrap_or(&empty);
        // each read's writer, in history order of the reads
        let mut wr: Vec<(usize, usize)> = Vec::new();
        for (k, r) in rs.iter().enumerate() {
            match writer(ws, r) {
                Some(w) => wr.push((k, w)),
                None => unknown_values += 1,
            }
        }
        reads += wr.len();
        let mut flagged = vec![false; rs.len()];
        for &(k, w) in &wr {
            let r = &rs[k];
            let wv = &ws[w];
            // a value whose write began only after the read ended
            if wv.call > r.ret {
                findings.push(Finding {
                    prop: "fresh-reads",
                    at: r.call,
                    summary: format!(
                        "a read of {obj} returned {}, a value whose write began only after the read ended",
                        wv.val.clone().unwrap_or_default()
                    ),
                    ops: vec![wv.op.unwrap_or(r.op), r.op],
                });
                flagged[k] = true;
                continue;
            }
            // the newest write acknowledged before the read began that is newer than the
            // value's write
            let newer = ws
                .iter()
                .filter(|x| x.status == Status::Ok && x.ret != NEVER)
                .filter(|x| x.op != wv.op && wv.ret < x.call && x.ret < r.call)
                .max_by_key(|x| x.ret);
            if let Some(x) = newer {
                let prop = if x.kind == WKind::Delete && r.val.is_some() {
                    "deletes-stay"
                } else {
                    "fresh-reads"
                };
                let summary = match (&r.val, x.kind) {
                    (Some(v), WKind::Delete) => format!(
                        "{obj} came back after its delete was acknowledged: a read that began later returned {v}"
                    ),
                    (None, _) => format!(
                        "an acknowledged {} of {obj} is not visible: a read that began after it was acknowledged found no object",
                        if x.kind == WKind::Create { "create" } else { "update" }
                    ),
                    (Some(v), _) => format!(
                        "a stale read of {obj}: a read returned {v}, but {} was acknowledged before the read began",
                        x.val.clone().unwrap_or_default()
                    ),
                };
                let mut used = vec![x.op.unwrap_or(r.op), r.op];
                if let Some(p) = wv.op {
                    used.insert(0, p);
                }
                findings.push(Finding {
                    prop,
                    at: r.call,
                    summary,
                    ops: used,
                });
                flagged[k] = true;
            }
        }
        // reads that go back in time: an earlier read (ended before this one began) saw a
        // write that began after this read's write was acknowledged
        for &(k2, w2) in &wr {
            if flagged[k2] {
                continue;
            }
            let r2 = &rs[k2];
            let back = wr
                .iter()
                .filter(|&&(k1, w1)| w1 != w2 && rs[k1].ret < r2.call && ws[w2].ret < ws[w1].call)
                .max_by_key(|&&(_, w1)| ws[w1].call);
            if let Some(&(k1, w1)) = back {
                let r1 = &rs[k1];
                let deleted_back = ws[w1].kind == WKind::Delete && r2.val.is_some();
                let summary = match (&r1.val, &r2.val) {
                    (None, Some(v)) if deleted_back => format!(
                        "{obj} came back: a read found no object after its delete, and a later read returned {v}"
                    ),
                    (Some(a), Some(b)) => format!(
                        "reads of {obj} went back in time: a read returned {a}, and a read that began after it ended returned the older {b}"
                    ),
                    (Some(a), None) => format!(
                        "reads of {obj} went back in time: a read returned {a}, and a read that began after it ended found no object"
                    ),
                    _ => format!("reads of {obj} went back in time"),
                };
                findings.push(Finding {
                    prop: if deleted_back {
                        "deletes-stay"
                    } else {
                        "monotonic-reads"
                    },
                    at: r2.call,
                    summary,
                    ops: vec![r1.op, r2.op],
                });
            }
        }
    }
    // lost updates: two acknowledged updates of one object that named the same version
    let mut updates_versioned = 0usize;
    let mut by_if: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, op) in ops.iter().enumerate() {
        if op.f != "update" || op.status != Status::Ok {
            continue;
        }
        let (Some(obj), Some(v)) = (op.inv.first().map(|s| pdec(s)), if_of(op.args())) else {
            continue;
        };
        updates_versioned += 1;
        by_if.entry((obj, v)).or_default().push(i);
    }
    for ((obj, v), us) in &by_if {
        if us.len() >= 2 {
            let (a, b) = (&ops[us[0]], &ops[us[1]]);
            findings.push(Finding {
                prop: "no-lost-updates",
                at: b.call as i64,
                summary: format!(
                    "a lost update of {obj}: two updates that both named version {v} were both acknowledged, so one overwrote the other ({} and {})",
                    a.inv.get(1).map(|t| pdec(t)).unwrap_or_default(),
                    b.inv.get(1).map(|t| pdec(t)).unwrap_or_default()
                ),
                ops: vec![us[0], us[1]],
            });
        }
    }
    // the final list against the final reads of single objects
    let mut listed = 0usize;
    let mut list_note = None;
    if let Some((li, list)) = &o.final_list {
        let mut last: BTreeMap<&str, &R> = BTreeMap::new();
        for (obj, rs) in &o.reads {
            if let Some(r) = rs.iter().rev().find(|r| r.fin) {
                last.insert(obj.as_str(), r);
            }
        }
        let shown = last.keys().filter(|k| list.contains_key(**k)).count();
        let found = last.values().filter(|r| r.val.is_some()).count();
        if shown == 0 && found > 0 {
            list_note = Some(format!(
                "the final list shows none of the {found} objects that their reads find (a page or a filter of the list?), so it was not judged"
            ));
        } else {
            for (obj, r) in &last {
                listed += 1;
                let l = list.get(*obj);
                let bad = match (&r.val, l) {
                    (Some(v), None) => Some(format!(
                        "after the faults healed, the list does not show {obj}, which a read of it found with {v}"
                    )),
                    (Some(v), Some(Some(u))) if u != v => Some(format!(
                        "after the faults healed, the list shows {obj} with {u}, but a read of it returned {v}"
                    )),
                    (None, Some(_)) => Some(format!(
                        "after the faults healed, the list still shows {obj}, which a read of it did not find"
                    )),
                    _ => None,
                };
                if let Some(s) = bad {
                    findings.push(Finding {
                        prop: "list-agrees",
                        at: ops[*li].call as i64,
                        summary: s,
                        ops: vec![r.op, *li],
                    });
                }
            }
        }
    }
    Judged {
        findings,
        reads,
        objects: o.writes.len(),
        updates_versioned,
        listed,
        versioned: o.versioned,
        unknown_values,
        list_note,
    }
}

fn n(x: usize) -> PyVal {
    PyVal::Int(crate::py::BigInt::from_i64(x as i64))
}

/// The check's result for each property, in [`PROPS`] order.
pub fn check(ops: &[Op], ev: &Events) -> Result<Vec<(&'static str, CheckResult)>, Crash> {
    let j = judge(ops);
    let mut out = Vec::new();
    for prop in PROPS {
        let mut mine: Vec<&Finding> = j.findings.iter().filter(|f| f.prop == prop).collect();
        mine.sort_by_key(|f| f.at);
        let judged = match prop {
            "no-lost-updates" => j.updates_versioned,
            "list-agrees" => j.listed,
            _ => j.reads,
        };
        let mut details = vec![
            ("ops".to_string(), n(ops.len())),
            ("objects".to_string(), n(j.objects)),
            ("judged".to_string(), n(judged)),
            ("findings".to_string(), n(mine.len())),
        ];
        if j.unknown_values > 0 && matches!(prop, "fresh-reads" | "monotonic-reads") {
            details.push(("unknown_values".to_string(), n(j.unknown_values)));
        }
        let res = match mine.first() {
            Some(f) => {
                // the summary is the result's first line; the explanation names the requests
                let mut ex = Vec::new();
                for &i in &f.ops {
                    ex.push(format!("  {}", op_words(&ops[i], ev)?));
                }
                if mine.len() > 1 {
                    ex.push(format!("{} more of this kind, the next:", mine.len() - 1));
                    for g in mine.iter().skip(1).take(3) {
                        let read = g.ops.last().map(|&i| op_words(&ops[i], ev)).transpose()?;
                        ex.push(format!("- {} ({})", g.summary, read.unwrap_or_default()));
                    }
                }
                details.push((
                    "witness".to_string(),
                    PyVal::List(f.ops.iter().map(|&i| n(ops[i].n)).collect()),
                ));
                CheckResult {
                    status: Outcome::Violation,
                    details,
                    summary: if mine.len() > 1 {
                        format!("{} ({} findings of this kind)", f.summary, mine.len())
                    } else {
                        f.summary.clone()
                    },
                    explanation: ex.join("\n"),
                    warnings: Vec::new(),
                }
            }
            None => {
                let summary = match prop {
                    "no-lost-updates" if !j.versioned => {
                        "not judged: the app's answers carry no version, so an update cannot name one (0 judged)".to_string()
                    }
                    "list-agrees" if j.list_note.is_some() => {
                        format!("{} (0 judged)", j.list_note.clone().unwrap_or_default())
                    }
                    _ => format!("{} ({judged} judged)", promise(prop)),
                };
                CheckResult {
                    status: Outcome::Ok,
                    details,
                    summary,
                    explanation: String::new(),
                    warnings: Vec::new(),
                }
            }
        };
        out.push((prop, res));
    }
    Ok(out)
}
