//! Milestone 566 (tentative number): the retry tester (docs/design/retry-tester.md).
//!
//! A real client sends a request again when its answer was lost or said "later", with the same
//! idempotency key or event id and the same body. The read-back (`hydo-drive readback`, the
//! messages check's `final:`) does that after the faults, for each HTTP resource with a `retry`
//! line, before it reads the items back:
//!
//! - It sends each write whose outcome is unknown (no answer, a cut connection, a 5xx, or a 408,
//!   409, 425 or 429 at the first try) again, and every `acked_every`-th acknowledged write once
//!   more. The write carries its key in the plan's `idempotency header`, else the item's id in its
//!   body is the key.
//! - An answer that says "later" (no answer, a 5xx, 408, 425, 429, or a 409 that does not say
//!   "already") is sent again every two seconds until the plan's window ends.
//! - A 2xx, or an answer that says the key's effect is already there (`dup`, or a 4xx whose body
//!   says "already" or "duplicate"), acknowledges the write: the read-back then reads it back as
//!   any acknowledged write, and counts its effects.
//! - The assertion `drive.<resource>.retry_answers` judges the answers: a retry that still says
//!   "later" or still fails (a 5xx) when the window ends broke it, and so did a refusal while the
//!   item's effect is there. A retry that never got an HTTP answer is not judged: the service did
//!   not serve.
//!
//! Each item's retries are one `send` of the messages history, with the item's own id (a retry
//! of the same intent, `hydo guide messages`), from the processes 800001 and up.

use super::{
    append, body_of, item_enc, outcomes, outcomes_file, read_item, record, send, sid_word,
};
use super::{tpl, Found};
use crate::json;
use crate::net::{Answer, Net};
use crate::plan::{self, Plan, Resource, Sid};
use std::collections::BTreeMap;
use std::io::Write;
use std::time::{Duration, Instant};

/// What one answer to a write says to a client that retries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// A 2xx: the first answer again, or the effect made now; with the system id when the answer
    /// gives the plan's one.
    Done(Option<String>),
    /// The key's effect is already there: a `dup` status, or a 4xx whose body says "already" or
    /// "duplicate"; with the system id when the answer gives it.
    Dup(Option<String>),
    /// A refusal: a 3xx or 4xx that says neither "later" nor "already", or a 2xx that refuses in
    /// its body.
    Refused,
    /// Try again later: 408, 409 without "already", 425, 429.
    Later,
    /// A 5xx: try again; one that still comes when the window ends is no correct answer.
    Failed,
    /// No HTTP answer: no connection, a timeout, or a cut connection.
    NoAnswer,
}

/// Whether an answer's body says that the key's effect is there already.
pub fn says_already(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("already") || t.contains("duplicate")
}

/// The system id of an item in a 2xx (or a duplicate's) answer, as the plan's `sid` reads it.
fn sid_of(r: &Resource, item: &str, a: &Answer) -> Option<String> {
    match &r.sid {
        Sid::Client => Some(item.to_string()),
        Sid::Json(f) => crate::ops::field(&a.text(), f),
        Sid::Location => a.header("location").map(|l| {
            l.trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(l)
                .to_string()
        }),
    }
}

/// What an answer to a write of `item` says.
pub fn classify(r: &Resource, item: &str, a: &Answer) -> Said {
    let dup = r.retry.as_ref().map(|x| x.dup.as_slice()).unwrap_or(&[]);
    let st = a.status;
    if st / 100 == 2 {
        return if super::body_refusal(&a.text()).is_some() {
            Said::Refused
        } else {
            Said::Done(sid_of(r, item, a))
        };
    }
    if dup.contains(&st)
        || (st / 100 == 4 && !matches!(st, 401 | 403 | 408 | 425 | 429) && says_already(&a.text()))
    {
        return Said::Dup(sid_of(r, item, a).filter(|s| s != item || r.sid == Sid::Client));
    }
    match st {
        408 | 409 | 425 | 429 => Said::Later,
        _ if st / 100 == 5 && st != 501 => Said::Failed,
        _ => Said::Refused,
    }
}

/// Whether the first answer of a write says "later" to a client that retries: the write's outcome
/// is then unknown, not failed (its effect may still come).
pub fn later_at_first(r: &Resource, item: &str, a: &Answer) -> bool {
    r.retry.is_some() && classify(r, item, a) == Said::Later
}

/// The header that carries the key of `item`, when the plan names one.
pub fn key_header(r: &Resource, item: &str) -> Vec<(String, String)> {
    r.idem_header
        .iter()
        .map(|h| (h.clone(), item.to_string()))
        .collect()
}

/// One send of the write of `item` again: the same path, body and key.
fn resend(r: &Resource, item: &str) -> Net<Answer> {
    let w = r.write.as_ref().expect("checked by the parser");
    let path = tpl(&w.path, item, "");
    let (body, mut extra) = body_of(r, item);
    extra.extend(key_header(r, item));
    send(r, &w.method, &path, &extra, &body)
}

/// One item's retries.
#[derive(Debug, Clone)]
pub struct Tried {
    pub item: String,
    /// Acknowledged before the retries (one of the sample), else unknown.
    pub acked: bool,
    pub sends: u32,
    pub last: Said,
    /// The last answer, for the message: `409 {"detail": ...}`.
    pub answer: String,
    /// Seconds from the first retry to the last answer.
    pub secs: u64,
}

/// The items of `r` that the read-back sends again: every unknown write, and every
/// `acked_every`-th acknowledged one (chosen by the item's id, so a replay chooses the same).
pub fn chosen(r: &Resource, outcome: &BTreeMap<String, String>) -> Vec<(String, bool)> {
    let every = r.retry.as_ref().map(|x| x.acked_every).unwrap_or(0);
    outcome
        .iter()
        .filter(|(i, _)| plan::resource_of(i) == r.id)
        .filter_map(|(i, o)| match o.as_str() {
            "unknown" => Some((i.clone(), false)),
            "ack" if every > 0 && crate::bits::seed_of(i).is_multiple_of(every) => {
                Some((i.clone(), true))
            }
            _ => None,
        })
        .collect()
}

/// How many requests a round sends at once.
const AT_ONCE: usize = 8;

/// The retries of every resource with a `retry` line, before the read-back's reads. Records each
/// item's retries as one `send`, and writes the acknowledged ones into `$HYDO_OUTCOMES`.
pub fn run(p: &Plan, out: &mut dyn Write) -> BTreeMap<String, Vec<Tried>> {
    let mut all = BTreeMap::new();
    let (outcome, _) = outcomes(&outcomes_file());
    let mut proc_n = 800_000u64;
    for r in p.resources.iter().filter(|r| r.retry.is_some()) {
        let window = r.retry.as_ref().map(|x| x.window_s).unwrap_or(60);
        let items = chosen(r, &outcome);
        if items.is_empty() {
            continue;
        }
        let chan = item_enc(&r.id);
        let start = Instant::now();
        let deadline = start + Duration::from_secs(window);
        let mut tried: Vec<Tried> = Vec::new();
        let mut procs: Vec<String> = Vec::new();
        for (item, acked) in &items {
            proc_n += 1;
            procs.push(proc_n.to_string());
            record(
                &proc_n.to_string(),
                "invoke",
                "send",
                &[chan.clone(), item_enc(item)],
            );
            tried.push(Tried {
                item: item.clone(),
                acked: *acked,
                sends: 0,
                last: Said::NoAnswer,
                answer: String::new(),
                secs: 0,
            });
        }
        let mut open: Vec<usize> = (0..tried.len()).collect();
        loop {
            for chunk in open.chunks(AT_ONCE) {
                let got: Vec<(usize, Net<Answer>)> = std::thread::scope(|sc| {
                    let hs: Vec<_> = chunk
                        .iter()
                        .map(|&k| {
                            let item = tried[k].item.clone();
                            sc.spawn(move || (k, resend(r, &item)))
                        })
                        .collect();
                    hs.into_iter().filter_map(|h| h.join().ok()).collect()
                });
                for (k, a) in got {
                    let t = &mut tried[k];
                    t.sends += 1;
                    t.secs = start.elapsed().as_secs();
                    match a {
                        Net::Answer(a) => {
                            t.last = classify(r, &t.item, &a);
                            t.answer = format!(
                                "{} {}",
                                a.status,
                                a.text()
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ")
                                    .chars()
                                    .take(100)
                                    .collect::<String>()
                            )
                            .trim_end()
                            .to_string();
                        }
                        Net::Fail(e) | Net::Unknown(e) => {
                            t.last = Said::NoAnswer;
                            t.answer = e.chars().take(100).collect();
                        }
                    }
                }
            }
            open.retain(|&k| matches!(tried[k].last, Said::Later | Said::Failed | Said::NoAnswer));
            if open.is_empty() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(2000));
        }
        let (mut done, mut refused, mut open_n) = (0, 0, 0);
        for (t, pr) in tried.iter().zip(&procs) {
            let item = item_enc(&t.item);
            let ackable = match &t.last {
                Said::Done(s) => Some(s.clone()),
                // a duplicate's answer acknowledges the write when the read-back can find the item
                // by it: by the client's id, or by the system id that the answer gives
                Said::Dup(s) if s.is_some() || r.sid == Sid::Client => Some(s.clone()),
                _ => None,
            };
            match (&ackable, &t.last) {
                (Some(sid), _) => {
                    done += 1;
                    let sid = sid.clone().unwrap_or_else(|| t.item.clone());
                    record(
                        pr,
                        "ok",
                        "send",
                        &[chan.clone(), format!("{item};o={}", item_enc(&sid))],
                    );
                    if sid != t.item {
                        append(
                            "HYDO_OUTCOMES",
                            &format!("{}~{} ack", t.item, sid_word(&sid)),
                        );
                    }
                    if !t.acked {
                        append("HYDO_OUTCOMES", &format!("{} ack", t.item));
                        append("HYDO_ACKED", &t.item);
                    }
                }
                (None, Said::Refused) => {
                    refused += 1;
                    record(pr, "fail", "send", &[chan.clone(), item]);
                }
                _ => {
                    open_n += 1;
                    record(pr, "info", "send", &[chan.clone(), item]);
                }
            }
        }
        let line = format!(
            "{} requests of {} sent again with the same key after the faults ({} unknown, {} acknowledged): {done} answered, {refused} refused, {open_n} without an answer in {window} s; the last answers: {}",
            tried.len(),
            r.id,
            tried.iter().filter(|t| !t.acked).count(),
            tried.iter().filter(|t| t.acked).count(),
            tally(&tried),
        );
        let _ = writeln!(out, "hydo-drive: {line}");
        // the console keeps it too: a run's directory has no copy of the read-back's own output
        super::say(&line);
        all.insert(r.id.clone(), tried);
    }
    all
}

/// How many items' last answers had each status (`409 x3, 201 x5, no answer x1`), the most
/// frequent first.
fn tally(tried: &[Tried]) -> String {
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for t in tried {
        let k = match &t.last {
            Said::NoAnswer => "no answer".to_string(),
            _ => t
                .answer
                .split_whitespace()
                .next()
                .unwrap_or("?")
                .to_string(),
        };
        *by.entry(k).or_default() += 1;
    }
    let mut v: Vec<(String, usize)> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.iter()
        .map(|(k, n)| format!("{k} x{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The number of effects of `item` (system id `sid`): the plan's `effects` read, else 1 when the
/// item's read finds it and 0 when it does not; None without an answer.
pub fn count(r: &Resource, item: &str, sid: &str) -> Option<u64> {
    if let Some(e) = &r.effects {
        let path = tpl(&e.path, item, sid);
        return match send(r, "GET", &path, &[], b"") {
            Net::Answer(a) if a.status / 100 == 2 => {
                let v = json::parse(&a.text())?;
                let at = v.at(&e.field)?;
                at.as_i64()
                    .and_then(|n| u64::try_from(n).ok())
                    .or_else(|| at.len().map(|n| n as u64))
            }
            _ => None,
        };
    }
    match read_item(r, &r.addr, item, sid) {
        Found::Yes => Some(1),
        Found::No(_) => Some(0),
        Found::NoAnswer(_) => None,
    }
}

/// The judgment of a resource's retries (`drive.<id>.retry_answers`), with the items' effect
/// counts (`counts`: the read-back's; an item without one is counted here).
pub fn judge(
    r: &Resource,
    tried: &[Tried],
    counts: &BTreeMap<String, Option<u64>>,
    sids: &BTreeMap<String, String>,
    out: &mut dyn Write,
) {
    let window = r.retry.as_ref().map(|x| x.window_s).unwrap_or(60);
    let (mut judged, mut unjudged) = (0usize, 0usize);
    let mut wrong: Vec<String> = Vec::new();
    for t in tried {
        let what = if t.acked {
            "an acknowledged write"
        } else {
            "a write without a clear answer"
        };
        let n = |t: &Tried| {
            counts.get(&t.item).copied().unwrap_or_else(|| {
                let sid = sids.get(&t.item).cloned().unwrap_or_else(|| t.item.clone());
                count(r, &t.item, &sid)
            })
        };
        match &t.last {
            Said::Done(_) | Said::Dup(_) => judged += 1,
            Said::NoAnswer => unjudged += 1,
            // still "later", or still failing, when the window ends: no correct answer in time
            // (a 5xx that the service gives a key for good while it serves other requests)
            Said::Later | Said::Failed => {
                judged += 1;
                let had = match n(t) {
                    Some(c) => format!(" ({c} effects)"),
                    None => String::new(),
                };
                wrong.push(format!(
                    "{} ({what}) answered {} to each of {} retries with the same key for {} s after the faults{had}",
                    t.item, t.answer, t.sends, t.secs.max(window)
                ));
            }
            Said::Refused => match n(t) {
                Some(0) if !t.acked => judged += 1,
                Some(c) => {
                    judged += 1;
                    let had = if t.acked && c == 0 {
                        "after its acknowledgement".to_string()
                    } else {
                        format!("while its effect is there ({c})")
                    };
                    wrong.push(format!(
                        "{} ({what}) answered {} to a retry with the same key {had}",
                        t.item, t.answer
                    ));
                }
                None => unjudged += 1,
            },
        }
    }
    if judged == 0 {
        if unjudged > 0 {
            let _ = writeln!(
                out,
                "hydo-drive: the retries of {} got no HTTP answer; not judged",
                r.id
            );
        }
        return;
    }
    let ok = wrong.is_empty();
    let msg = if ok {
        format!(
            "every retry of {} with the same key got a correct answer within {window} s ({judged} judged)",
            r.id
        )
    } else {
        format!(
            "{} of {judged} retries of {} with the same key got no correct answer within {window} s: {}",
            wrong.len(),
            r.id,
            wrong.iter().take(5).cloned().collect::<Vec<_>>().join("; ")
        )
    };
    let _ = writeln!(out, "hydo-drive: {msg}");
    if !ok {
        super::say(&msg);
    }
    crate::ops::assertion(
        &format!("drive.{}.retry_answers", r.id),
        ok,
        &msg,
        &[
            ("judged", judged.to_string()),
            ("unjudged", unjudged.to_string()),
            (
                "items",
                wrong
                    .iter()
                    .filter_map(|w| w.split_whitespace().next())
                    .take(10)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
        ],
    );
}
