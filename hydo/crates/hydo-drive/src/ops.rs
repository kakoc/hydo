//! The operations of Milestone 429 (tentative number): what the findings of the hand-written
//! clients needed and a plan of reads by id did not make (docs/design/auto-onboard.md).
//!
//! - Kept names: a setup's answer gives a later line its parent's id (`keep team id`, then
//!   `{team}`), kept in `$HYDO_OUTCOMES` as `@<name>~<value> var`, so the recovery boot after a
//!   power cut has them too.
//! - Lists (`list`, `count`): at the end every acknowledged item that its own read finds shows in
//!   the collection's list within `settle`, and the list's count is at least their number. A
//!   list that a cache serves stale shows here (Directus's finding after Redis starts again from
//!   its snapshot). `hydo-drive list` reads the list during the workload, as a client does.
//! - Partial updates and aggregates (`patch`, `aggregate`, `children`): `hydo-drive patch` changes
//!   one field of the parent while other commands create children; at the end the aggregate
//!   field minus the number of children is what it was at `init` (Mattermost's finding: a header
//!   change wrote back an old message count).
//! - Jobs (`job`, `jid`, `status`, `done`, `ends`): work that the API answers before it is done.
//!   Each acknowledged job is kept as `^<item>~<job id> job`, and `hydo-drive jobs` (an
//!   `eventually_` check) passes when every one is in a state of `done` (n8n's finding:
//!   executions left `running` for good after PostgreSQL restarted).
//! - Documented losses (`documented`): acknowledged items missing after a fault that the system's
//!   documentation excludes are the finding `drive.<id>.documented_loss`, which `hydo onboard
//!   --auto` lists in `hydo/known-findings.yaml`, instead of lost writes.
//!
//! The judgments of the end are assertion records (`HYDO-ASSERT`, hydo/ASSERTIONS.md) of the
//! type `always_or_unreachable`, with the ids `drive.<resource>.<property>`.

use super::{
    append, emit, items, outcomes_file, pct_decode, say, send, sid_word, state_dir, tpl, Plan,
};
use crate::json::{self, Value};
use crate::net::{self, Net};
use crate::plan::{self, Req, Resource};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- kept names

/// The kept names: the state folder's, then `$HYDO_OUTCOMES`'s (which a power cut carries).
pub fn vars() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    if let Ok(t) = std::fs::read_to_string(state_dir().join("vars")) {
        for l in t.lines() {
            if let Some((k, v)) = l.split_once('\t') {
                m.insert(k.to_string(), v.to_string());
            }
        }
    }
    m.extend(outcome_vars(&outcomes_file()));
    m
}

/// The kept names of `$HYDO_OUTCOMES` alone: its `@<name>~<value> var` lines, the last of each.
fn outcome_vars(outcomes: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for l in outcomes.lines() {
        if let Some(w) = l
            .strip_prefix('@')
            .and_then(|r| r.split_whitespace().next())
        {
            if let Some((k, v)) = w.split_once('~') {
                m.insert(k.to_string(), pct_decode(v));
            }
        }
    }
    m
}

/// Milestone 521: the kept names that the state folder has and `$HYDO_OUTCOMES` lacks (or has
/// with another value), as their `@<name>~<value> var` lines. `init` keeps them in both, but
/// without `test.first_records: true` a run's `$HYDO_OUTCOMES` starts empty, and the state
/// folder (in `/tmp`) is gone in the recovery boot after a power cut, so a later line's
/// `{<name>}` was empty there and its request failed (an answer `400 Object not found`), which
/// hydo reported as the system's failure.
pub fn missing_var_lines(state_vars: &str, outcomes: &str) -> Vec<String> {
    let have = outcome_vars(outcomes);
    let mut want: BTreeMap<&str, &str> = BTreeMap::new();
    for l in state_vars.lines() {
        if let Some((k, v)) = l.split_once('\t') {
            want.insert(k, v);
        }
    }
    want.into_iter()
        .filter(|(k, v)| have.get(*k).map(String::as_str) != Some(*v))
        .map(|(k, v)| format!("@{k}~{} var", sid_word(v)))
        .collect()
}

/// Milestone 521: a command of the workload first writes the kept names that `$HYDO_OUTCOMES`
/// lacks into it ([`missing_var_lines`]), so that a power cut carries them into the recovery
/// boot as it carries the outcomes, with or without `test.first_records`. A run whose
/// `$HYDO_OUTCOMES` already has them (`hydo onboard --auto` sets `first_records`) writes
/// nothing.
pub fn carry_vars() {
    let Ok(t) = std::fs::read_to_string(state_dir().join("vars")) else {
        return;
    };
    for l in missing_var_lines(&t, &outcomes_file()) {
        append("HYDO_OUTCOMES", &l);
    }
}

fn set_var(name: &str, value: &str) {
    let _ = std::fs::create_dir_all(state_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(state_dir().join("vars"))
    {
        let _ = writeln!(f, "{name}\t{value}");
    }
    append("HYDO_OUTCOMES", &format!("@{name}~{} var", sid_word(value)));
}

/// A field of a JSON answer: a parsed path (`data.0.id`), else the first field of that name.
pub fn field(text: &str, path: &str) -> Option<String> {
    json::parse(text)
        .and_then(|v| v.at(path).and_then(Value::word).map(str::to_string))
        .or_else(|| net::json_path(text, path))
}

/// The `keep` lines of a setup request, from its answer.
pub fn keep(_r: &Resource, s: &Req, answer: &str) -> Result<(), String> {
    for (name, path) in &s.keep {
        match field(answer, path) {
            Some(v) => set_var(name, &v),
            None => {
                return Err(format!(
                    "the answer has no {path} for `keep {name}`: {}",
                    answer.chars().take(160).collect::<String>()
                ))
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- assertion records

fn jstr(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// One `HYDO-ASSERT` record of the type `always_or_unreachable`, with sorted keys.
pub fn assertion(id: &str, ok: bool, msg: &str, details: &[(&str, String)]) {
    let mut d: Vec<&(&str, String)> = details.iter().collect();
    d.sort_by_key(|x| x.0);
    let det = d
        .iter()
        .map(|(k, v)| format!("{}:{}", jstr(k), jstr(v)))
        .collect::<Vec<_>>()
        .join(",");
    emit(&format!(
        "HYDO-ASSERT {{\"details\":{{{det}}},\"id\":{},\"msg\":{},\"ok\":{ok},\"t\":\"always_or_unreachable\"}}\n",
        jstr(id),
        jstr(msg)
    ));
}

// ---------------------------------------------------------------- reads

/// A GET with the session (a 401 signs in again): the answer's text when it is 2xx.
fn get(r: &Resource, path: &str) -> Result<String, String> {
    match send(r, "GET", path, &[], b"") {
        Net::Answer(a) if a.status / 100 == 2 => Ok(a.text()),
        Net::Answer(a) => Err(format!(
            "GET {path}: {} {}",
            a.status,
            a.text().chars().take(120).collect::<String>()
        )),
        Net::Fail(e) | Net::Unknown(e) => Err(format!("GET {path}: {e}")),
    }
}

/// The words of the list's answer and its count.
pub fn list_now(r: &Resource) -> Result<(BTreeSet<String>, Option<i64>), String> {
    let li = r.list.as_ref().ok_or("no list")?;
    let path = tpl(&li.path, "list", "");
    let text = get(r, &path)?;
    let v = json::parse(&text).ok_or(format!("GET {path}: an answer that is no JSON"))?;
    let mut w = BTreeSet::new();
    v.words(&mut w);
    let count = match &li.count {
        Some(c) => Some(
            v.at(c)
                .and_then(Value::as_i64)
                .ok_or(format!("GET {path}: the answer has no count at {c}"))?,
        ),
        None => None,
    };
    Ok((w, count))
}

/// Whether a list's words show an item: its value, its id, or a system id that is not a bare
/// number (a number may be any count of the answer).
pub fn shows(words: &BTreeSet<String>, item: &str, sid: &str) -> bool {
    words.contains(&plan::value_of(item))
        || words.contains(item)
        || (sid != item && !sid.bytes().all(|c| c.is_ascii_digit()) && words.contains(sid))
}

/// The number that a page of a list holds at most, from its `per_page=`, `limit=` or
/// `page_size=` (a list cut there counts no more children).
fn page_limit(path: &str) -> Option<usize> {
    let q = path.split_once('?')?.1;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        matches!(k, "per_page" | "limit" | "page_size" | "pageSize" | "size")
            .then(|| v.parse().ok())
            .flatten()
    })
}

/// The aggregate field and the number of children now.
fn aggregate_now(r: &Resource) -> Result<(i64, i64, Option<usize>), String> {
    let ag = r.aggregate.as_ref().ok_or("no aggregate")?;
    let path = tpl(&ag.path, "aggregate", "");
    let text = get(r, &path)?;
    let a = json::parse(&text)
        .and_then(|v| v.at(&ag.field).and_then(Value::as_i64))
        .ok_or(format!("GET {path}: no number at {}", ag.field))?;
    let (cp, cf) = ag.children.as_ref().ok_or("no children line")?;
    let cpath = tpl(cp, "aggregate", "");
    let ct = get(r, &cpath)?;
    let c = json::parse(&ct)
        .and_then(|v| v.at(cf).and_then(Value::len))
        .ok_or(format!("GET {cpath}: no list at {cf}"))?;
    Ok((a, c as i64, page_limit(&cpath)))
}

fn agg_var(r: &Resource) -> String {
    format!("agg_{}", r.id)
}

// ---------------------------------------------------------------- jobs

/// One job of `r`: its id, or why there is none (failed: the request was refused).
fn start_job(r: &Resource, item: &str) -> Result<String, (bool, String)> {
    let j = r.job.as_ref().expect("checked");
    let path = tpl(&j.req.path, item, "");
    let body = tpl(&j.req.body, item, "");
    match send(r, &j.req.method, &path, &[], body.as_bytes()) {
        Net::Answer(a) if a.status / 100 == 2 => {
            let f = j.jid.as_deref().unwrap_or(".");
            field(&a.text(), f).ok_or((
                false,
                format!(
                    "{} {path} answered {} without the job's id at {f}: {}",
                    j.req.method,
                    a.status,
                    a.text().chars().take(160).collect::<String>()
                ),
            ))
        }
        Net::Answer(a) if a.status / 100 == 4 => Err((
            true,
            format!(
                "{} {path}: {} {}",
                j.req.method,
                a.status,
                a.text().chars().take(160).collect::<String>()
            ),
        )),
        Net::Answer(a) => Err((false, format!("{} {path}: {}", j.req.method, a.status))),
        Net::Fail(e) => Err((true, e)),
        Net::Unknown(e) => Err((false, e)),
    }
}

/// A job's state now: (ended, the state's value).
fn job_state(r: &Resource, jid: &str) -> Result<(bool, String), String> {
    let j = r.job.as_ref().expect("checked");
    let path = tpl(j.status.as_deref().unwrap_or("/"), "job", "").replace("{jid}", jid);
    match send(r, "GET", &path, &[], b"") {
        Net::Answer(a) if a.status / 100 == 2 => {
            let st = field(&a.text(), &j.field).unwrap_or_else(|| "-".into());
            Ok((j.done.contains(&st), st))
        }
        // the job's record is gone: it did not end in a state that says so
        Net::Answer(a) if a.status == 404 || a.status == 410 => Ok((false, "missing".into())),
        Net::Answer(a) => Err(format!("GET {path}: {}", a.status)),
        Net::Fail(e) | Net::Unknown(e) => Err(e),
    }
}

/// The acknowledged jobs: (resource, item, job id), from `$HYDO_OUTCOMES`.
pub fn jobs(text: &str) -> Vec<(String, String, String)> {
    let mut o = Vec::new();
    for l in text.lines() {
        let Some(w) = l
            .strip_prefix('^')
            .and_then(|r| r.split_whitespace().next())
        else {
            continue;
        };
        if let Some((item, jid)) = w.split_once('~') {
            o.push((
                plan::resource_of(item).to_string(),
                item.to_string(),
                pct_decode(jid),
            ));
        }
    }
    o
}

// ---------------------------------------------------------------- init's trials

/// The trials of the new lines, after the trial write: the list shows it, the aggregate's base,
/// a patch, and one job that ends. An error names the line to fix.
pub fn init_ops(r: &Resource, deadline: Instant) -> Result<(), String> {
    let trial = plan::item_id(&r.id, "trial");
    let soon = |s: u64| Instant::now() + Duration::from_secs(s);
    if r.list.is_some() {
        let until = soon(30).max(deadline);
        loop {
            match list_now(r) {
                Ok((w, _)) if shows(&w, &trial, "") => break,
                Ok(_) if Instant::now() >= until => {
                    return Err(format!("the list does not show the trial write {trial}; fix the `list` line of hydo/workload/helper_drive.conf"))
                }
                Err(e) if e.contains("no count") => {
                    return Err(format!("{e}; fix the `count` line of hydo/workload/helper_drive.conf"))
                }
                Err(e) if Instant::now() >= until => {
                    return Err(format!("{e}; fix the `list` line of hydo/workload/helper_drive.conf"))
                }
                _ => std::thread::sleep(Duration::from_millis(1000)),
            }
        }
    }
    if let Some(q) = &r.patch {
        let path = tpl(&q.path, &trial, "");
        let body = tpl(&q.body, &trial, "");
        match send(r, &q.method, &path, &[], body.as_bytes()) {
            Net::Answer(a) if a.status / 100 == 2 => {}
            Net::Answer(a) => {
                return Err(format!(
                    "the trial patch {} {path} answered {}: {}; fix the `patch` line of hydo/workload/helper_drive.conf",
                    q.method,
                    a.status,
                    a.text().chars().take(160).collect::<String>()
                ))
            }
            Net::Fail(e) | Net::Unknown(e) => return Err(format!("the trial patch: {e}")),
        }
    }
    if r.aggregate.is_some() {
        let until = soon(30).max(deadline);
        loop {
            match aggregate_now(r) {
                Ok((a, c, _)) => {
                    set_var(&agg_var(r), &(a - c).to_string());
                    break;
                }
                Err(e) if Instant::now() >= until => {
                    return Err(format!("{e}; fix the `aggregate` or `children` line of hydo/workload/helper_drive.conf"))
                }
                Err(_) => std::thread::sleep(Duration::from_millis(1000)),
            }
        }
    }
    if let Some(j) = &r.job {
        let item = plan::item_id(&r.id, "trialjob");
        let jid = start_job(r, &item).map_err(|(_, e)| {
            format!("the trial job: {e}; fix the `job` or `jid` line of hydo/workload/helper_drive.conf")
        })?;
        let until = soon(j.ends_s.min(120));
        loop {
            match job_state(r, &jid) {
                Ok((true, _)) => break,
                Ok((false, st)) if Instant::now() >= until => {
                    return Err(format!("the trial job {jid} is still `{st}` after {} s; fix the `status` or `done` line of hydo/workload/helper_drive.conf", j.ends_s.min(120)))
                }
                Err(e) if Instant::now() >= until => {
                    return Err(format!("the trial job {jid}: {e}; fix the `status` line of hydo/workload/helper_drive.conf"))
                }
                _ => std::thread::sleep(Duration::from_millis(1000)),
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the commands

fn seed() -> u64 {
    std::env::var("HYDO_SEED")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

fn entry() -> String {
    std::env::var("HYDO_CMD_ID")
        .ok()
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| std::process::id().to_string())
}

/// The resource of a command among those that have the line: the seed chooses.
fn pick(p: &Plan, has: impl Fn(&Resource) -> bool) -> Option<&Resource> {
    let rs: Vec<&Resource> = p.resources.iter().filter(|r| has(r)).collect();
    if rs.is_empty() {
        return None;
    }
    Some(rs[(seed() % rs.len() as u64) as usize])
}

/// `hydo-drive list`: one read of a list, as a client makes it. It judges nothing (the read-back
/// does, at the end), and says how many of the items acknowledged before it the list showed.
pub fn cmd_list(p: &Plan, out: &mut dyn Write) -> i32 {
    let Some(r) = pick(p, |r| r.list.is_some()) else {
        let _ = writeln!(out, "hydo-drive: the plan has no `list` line");
        return 2;
    };
    let acked: Vec<(String, String)> = items(p)
        .remove(&r.id)
        .unwrap_or_default()
        .into_iter()
        .filter(|x| x.1)
        .map(|x| (x.0, x.2))
        .collect();
    match list_now(r) {
        Ok((w, count)) => {
            let shown = acked.iter().filter(|(i, s)| shows(&w, i, s)).count();
            let c = count.map(|c| format!(", count {c}")).unwrap_or_default();
            let _ = writeln!(
                out,
                "hydo-drive: the list of {} shows {shown} of the {} items acknowledged before it{c}",
                r.id,
                acked.len()
            );
            0
        }
        Err(e) => {
            let _ = writeln!(out, "hydo-drive: the list of {}: {e}", r.id);
            1
        }
    }
}

/// The read of the list after an acknowledged write: one line, nothing judged.
pub fn list_after_write(r: &Resource, out: &mut dyn Write) {
    let said = match list_now(r) {
        Ok((w, c)) => format!(
            "the list of {} answered ({} words{})",
            r.id,
            w.len(),
            c.map(|c| format!(", count {c}")).unwrap_or_default()
        ),
        Err(e) => format!("the list of {}: {e}", r.id),
    };
    let _ = writeln!(out, "hydo-drive: {said}");
}

/// One partial update of the `patch` line with the value of `item`: (2xx, what it answered).
fn patch_once(r: &Resource, item: &str) -> (bool, String) {
    let q = r.patch.as_ref().expect("picked");
    let path = tpl(&q.path, item, "");
    let body = tpl(&q.body, item, "");
    match send(r, &q.method, &path, &[], body.as_bytes()) {
        Net::Answer(a) if a.status / 100 == 2 => {
            (true, format!("{} {path}: {}", q.method, a.status))
        }
        Net::Answer(a) => (
            false,
            format!(
                "{} {path}: {} {}",
                q.method,
                a.status,
                a.text().chars().take(120).collect::<String>()
            ),
        ),
        Net::Fail(e) | Net::Unknown(e) => (false, format!("{} {path}: {e}", q.method)),
    }
}

/// `hydo-drive patch`: a partial update of the `patch` line, with the command's own value. When
/// the resource has an `aggregate`, the command sends two updates and two children at the same
/// moment, so an update that writes back an old aggregate meets a child's increment (the
/// children are not items of the history; the aggregate's check counts them).
pub fn cmd_patch(p: &Plan, out: &mut dyn Write) -> i32 {
    let Some(r) = pick(p, |r| r.patch.is_some()) else {
        let _ = writeln!(out, "hydo-drive: the plan has no `patch` line");
        return 2;
    };
    let e = entry();
    if r.aggregate.is_none() {
        let (ok, said) = patch_once(r, &plan::item_id(&r.id, &format!("p{e}")));
        let _ = writeln!(out, "hydo-drive: {said}");
        return i32::from(!ok);
    }
    let start = std::sync::Barrier::new(4);
    let said: Vec<(bool, String)> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..4)
            .map(|k| {
                let (start, e) = (&start, &e);
                sc.spawn(move || {
                    start.wait();
                    if k < 2 {
                        patch_once(r, &plan::item_id(&r.id, &format!("p{e}x{k}")))
                    } else {
                        let item = plan::item_id(&r.id, &format!("c{e}x{k}"));
                        match crate::write_item(r, &item) {
                            crate::Outcome::Ack(sid) => (true, format!("child {item}: {sid}")),
                            crate::Outcome::Fail(x) | crate::Outcome::Unknown(x) => {
                                (true, format!("child {item}: {x}"))
                            }
                        }
                    }
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().unwrap_or((false, "a thread stopped".into())))
            .collect()
    });
    for (_, l) in &said {
        let _ = writeln!(out, "hydo-drive: {l}");
    }
    i32::from(!said.iter().take(2).any(|x| x.0))
}

/// `hydo-drive job`: one job; an acknowledged one is kept for `hydo-drive jobs`.
pub fn cmd_job(p: &Plan, out: &mut dyn Write) -> i32 {
    let Some(r) = pick(p, |r| r.job.is_some()) else {
        let _ = writeln!(out, "hydo-drive: the plan has no `job` line");
        return 2;
    };
    let item = plan::item_id(&r.id, &format!("j{}", entry()));
    match start_job(r, &item) {
        Ok(jid) => {
            append("HYDO_OUTCOMES", &format!("^{item}~{} job", sid_word(&jid)));
            let _ = writeln!(out, "hydo-drive: job {item} acknowledged as {jid}");
            0
        }
        Err((failed, e)) => {
            let what = if failed { "failed" } else { "unknown" };
            let _ = writeln!(out, "hydo-drive: job {item} {what}: {e}");
            1
        }
    }
}

/// `hydo-drive jobs`: every acknowledged job is in a state of its `done` line (an
/// `eventually_` check: it fails while one is not).
pub fn cmd_jobs(p: &Plan, out: &mut dyn Write) -> i32 {
    let all = jobs(&outcomes_file());
    let mut open: Vec<String> = Vec::new();
    let mut unread = 0;
    for (rid, item, jid) in &all {
        let Some(r) = p.find(rid).filter(|r| r.job.is_some()) else {
            continue;
        };
        match job_state(r, jid) {
            Ok((true, _)) => {}
            Ok((false, st)) => open.push(format!("{item} (job {jid}) is `{st}`")),
            Err(e) => {
                unread += 1;
                open.push(format!("{item} (job {jid}) could not be read: {e}"));
            }
        }
    }
    if open.is_empty() {
        let _ = writeln!(
            out,
            "hydo-drive: every one of the {} acknowledged jobs has ended",
            all.len()
        );
        return 0;
    }
    let _ = writeln!(
        out,
        "hydo-drive: {} of the {} acknowledged jobs have not ended ({unread} unread): {}",
        open.len(),
        all.len(),
        open.iter().take(8).cloned().collect::<Vec<_>>().join("; ")
    );
    1
}

// ---------------------------------------------------------------- documented losses

/// The fault of this run that the resource's `documented` line names, from `$HYDO_FAULTS`
/// (`guest.faults_file`): (what it was, the documentation's reason).
pub fn documented_fault(r: &Resource) -> Option<(String, String)> {
    let d = r.documented.as_ref()?;
    let path = std::env::var("HYDO_FAULTS").ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    for l in text.lines() {
        let mut f = l.split_whitespace();
        let (Some(kind), target) = (f.next(), f.next()) else {
            continue;
        };
        if kind == "cut" && d.faults.iter().any(|k| k == "cut") {
            return Some(("a power cut of the whole guest".into(), d.reason.clone()));
        }
        if kind == "power-loss"
            && d.faults.iter().any(|k| k == "power-loss")
            && target.is_some()
            && target == r.service.as_deref()
        {
            return Some((
                format!("a power loss of {}", target.unwrap_or("")),
                d.reason.clone(),
            ));
        }
        // Milestone 445 (tentative number): a fault that restarts the resource's service
        let restarts = match kind {
            "kill" => Some("a kill"),
            "stop" => Some("a stop"),
            "restart" => Some("a restart"),
            _ => None,
        };
        if let Some(w) = restarts.filter(|_| {
            d.faults.iter().any(|k| k == kind) && target.is_some() && target == r.service.as_deref()
        }) {
            return Some((format!("{w} of {}", target.unwrap_or("")), d.reason.clone()));
        }
    }
    None
}

/// The known finding of a documented loss.
pub fn documented_loss(r: &Resource, what: &str, why: &str, lost: &[String], out: &mut dyn Write) {
    let msg = format!(
        "{} acknowledged items of {} are missing after {what}, a loss that the system documents: {why}",
        lost.len(),
        r.id
    );
    let _ = writeln!(out, "hydo-drive: {msg}");
    say(&msg);
    assertion(
        &format!("drive.{}.documented_loss", r.id),
        false,
        &msg,
        &[
            (
                "items",
                lost.iter().take(10).cloned().collect::<Vec<_>>().join(" "),
            ),
            ("fault", what.to_string()),
        ],
    );
}

// ---------------------------------------------------------------- the end's judgments

/// The read-back's judgments of a resource's list, count and aggregate. `present` are the
/// acknowledged items that their own reads found.
pub fn judge_end(p: &Plan, r: &Resource, present: &[(String, String)], out: &mut dyn Write) {
    if r.list.is_some() {
        let deadline = Instant::now() + Duration::from_secs(p.settle_s);
        let mut last: Option<(Vec<String>, Option<i64>)> = None;
        let mut err = String::new();
        loop {
            match list_now(r) {
                Ok((w, count)) => {
                    let missing: Vec<String> = present
                        .iter()
                        .filter(|(i, s)| !shows(&w, i, s))
                        .map(|(i, _)| i.clone())
                        .collect();
                    let done =
                        missing.is_empty() && count.is_none_or(|c| c >= present.len() as i64);
                    last = Some((missing, count));
                    if done {
                        break;
                    }
                }
                Err(e) => err = e,
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        match last {
            None => {
                let _ = writeln!(
                    out,
                    "hydo-drive: the list of {} could not be read: {err}",
                    r.id
                );
            }
            Some((missing, count)) => {
                let ok = missing.is_empty();
                let msg = if ok {
                    format!(
                        "the list of {} shows every acknowledged item ({})",
                        r.id,
                        present.len()
                    )
                } else {
                    format!(
                        "the list of {} lacks {} of the {} acknowledged items that their own reads find, {} s after the end",
                        r.id,
                        missing.len(),
                        present.len(),
                        p.settle_s
                    )
                };
                let _ = writeln!(out, "hydo-drive: {msg}");
                assertion(
                    &format!("drive.{}.list_shows_acked", r.id),
                    ok,
                    &msg,
                    &[(
                        "missing",
                        missing
                            .iter()
                            .take(10)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" "),
                    )],
                );
                if let Some(c) = count {
                    let ok = c >= present.len() as i64;
                    let msg = format!(
                        "the count of the list of {} is {c}, and {} acknowledged items are there",
                        r.id,
                        present.len()
                    );
                    let _ = writeln!(out, "hydo-drive: {msg}");
                    assertion(&format!("drive.{}.count_counts_acked", r.id), ok, &msg, &[]);
                }
            }
        }
    }
    if r.aggregate.is_some() {
        let Some(base) = vars().get(&agg_var(r)).and_then(|v| v.parse::<i64>().ok()) else {
            let _ = writeln!(
                out,
                "hydo-drive: the aggregate of {} has no value from init; not judged",
                r.id
            );
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(p.settle_s);
        let mut last: Option<(i64, i64, Option<usize>)> = None;
        let mut err = String::new();
        loop {
            match aggregate_now(r) {
                Ok(x) => {
                    let done = x.0 - x.1 == base;
                    last = Some(x);
                    if done {
                        break;
                    }
                }
                Err(e) => err = e,
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        let ag = r.aggregate.as_ref().expect("checked");
        match last {
            None => {
                let _ = writeln!(
                    out,
                    "hydo-drive: the aggregate of {} could not be read: {err}",
                    r.id
                );
            }
            Some((_, c, Some(lim))) if c as usize >= lim => {
                let _ = writeln!(
                    out,
                    "hydo-drive: the children of {} fill a page of {lim}; the aggregate is not judged",
                    r.id
                );
            }
            Some((a, c, _)) => {
                let ok = a - c == base;
                let msg = format!(
                    "the aggregate {} of {} is {a} with {c} children, and it was {base} more than the children at init",
                    ag.field, r.id
                );
                let _ = writeln!(out, "hydo-drive: {msg}");
                assertion(
                    &format!("drive.{}.aggregate_matches_children", r.id),
                    ok,
                    &msg,
                    &[
                        ("aggregate", a.to_string()),
                        ("children", c.to_string()),
                        ("base", base.to_string()),
                    ],
                );
            }
        }
    }
}
