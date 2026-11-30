//! hydo-drive: the ready-made client of `hydo onboard --auto` (docs/design/auto-onboard.md;
//! hydo/onboard/MANIFEST.md, "A client without code").
//!
//! One static guest program, driven by the plan file that the generator writes
//! (`/hydo/workload/helper_drive.conf`, src/plan.rs). It writes items of its own through the
//! system's API, records each write as a `send` of a messages history (`drive`), and reads every
//! acknowledged item back at the end, so the messages check's `acked_outcome` judges them:
//!
//! - `hydo-drive write`: one write (a test-composer driver), to the resource that `HYDO_SEED`
//!   chooses. The item is `<resource>-<HYDO_CMD_ID>` with the value `hydo-<item>`. Exit 0
//!   acknowledged, 1 failed or unknown; the outcome goes to `$HYDO_OUTCOMES` and `$HYDO_ACKED`.
//! - `hydo-drive readback`: the check's `final:`. For each acknowledged or unknown item it reads
//!   the item and writes a `status` record: found with its value `s=ok;f=1`; missing after the
//!   plan's `settle` seconds `s=ok;f=0` for an acknowledged item (its effect is gone) and
//!   `s=fail;f=0` for an unknown one; no answer at all `info`.
//! - `hydo-drive replicas`: an `eventually_` check, every replica holds what its primary holds.
//! - `hydo-drive serves`: an `eventually_` check, every resource takes a write and shows it.
//! - `hydo-drive init`: a `first_` command, the plan's setup requests, then one trial write and
//!   read per resource; a plan that the system refuses stops here with one plain line.
//! - `hydo-drive ready redis|http <host:port>`: a readiness check.

pub mod net;
pub mod plan;

use net::{Net, Resp};
use plan::{Ack, Kind, Plan, Resource, Sid};
use std::collections::BTreeMap;
use std::io::Write;
use std::time::{Duration, Instant};

pub const USAGE: &str = "hydo-drive: the ready-made client of `hydo onboard --auto` (hydo/onboard/MANIFEST.md, \"A client without code\")
  hydo-drive write [--resource <id>]     one write, recorded in the messages history drive
  hydo-drive readback                    the final read-back of every acknowledged write
  hydo-drive replicas                    every replica holds what its primary holds (eventually_)
  hydo-drive serves                      every resource takes a write and shows it (eventually_)
  hydo-drive init [--wait S]             the plan's setup, then a trial write and read per resource
  hydo-drive ready redis|http <host:port> [/path]   the server answers (a path: with 2xx)
  hydo-drive config                      the plan as read
the plan: /hydo/workload/helper_drive.conf ($HYDO_DRIVE_CONF)
";

pub const HISTORY: &str = "drive";

fn conf_path() -> String {
    std::env::var("HYDO_DRIVE_CONF").unwrap_or_else(|_| "/hydo/workload/helper_drive.conf".into())
}

pub fn load() -> Result<Plan, String> {
    let p = conf_path();
    let t = std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"))?;
    Plan::parse(&t).map_err(|e| format!("{p}: {e}"))
}

// ---------------------------------------------------------------- history records

fn now_ns() -> String {
    match std::fs::read_to_string("/proc/uptime") {
        Ok(s) => match s.split_whitespace().next().and_then(|u| u.split_once('.')) {
            Some((a, b))
                if a.bytes().all(|c| c.is_ascii_digit())
                    && b.bytes().all(|c| c.is_ascii_digit())
                    && b.len() <= 9 =>
            {
                format!("{a}{b}{}", "0".repeat(9 - b.len()))
            }
            _ => "-".into(),
        },
        Err(_) => "-".into(),
    }
}

/// Where the records and the plain lines go: `/dev/console` (`HYDO_HIST_OUT=<path>|stderr|off`).
pub fn emit(line: &str) {
    let v = std::env::var("HYDO_HIST_OUT").unwrap_or_default();
    if v == "off" {
        return;
    }
    if v == "stderr" {
        let _ = std::io::stderr().write_all(line.as_bytes());
        return;
    }
    let p = if v.is_empty() {
        "/dev/console".to_string()
    } else {
        v
    };
    match std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&p)
    {
        Ok(mut f) => {
            let _ = f.write_all(line.as_bytes());
        }
        Err(_) => {
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }
}

/// An item value, encoded as the messages records want (`hydo guide messages`).
pub fn item_enc(s: &str) -> String {
    if s.is_empty() {
        return "%".into();
    }
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        let c = ch as u32;
        if ch == '%' || c <= 0x20 || c == 0x7f || "@,[]:;=".contains(ch) {
            for b in ch.to_string().bytes() {
                o.push_str(&format!("%{b:02X}"));
            }
        } else {
            o.push(ch);
        }
    }
    o
}

pub fn record(proc_: &str, typ: &str, f: &str, args: &[String]) {
    let mut s = format!("HYDO-HIST {HISTORY} {proc_} {typ} {} {f}", now_ns());
    for a in args {
        s.push(' ');
        s.push_str(a);
    }
    s.push('\n');
    emit(&s);
}

fn append(var: &str, line: &str) {
    if let Ok(p) = std::env::var(var) {
        if !p.is_empty() {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&p)
            {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

/// A line that a person reads in the run's console: `hydo-drive: <text>`.
pub fn say(text: &str) {
    emit(&format!("hydo-drive: {text}\n"));
}

// ---------------------------------------------------------------- the operations

/// What a write ended as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Acknowledged, with the system's id of the item.
    Ack(String),
    Fail(String),
    Unknown(String),
}

/// The key of an item in a Redis-compatible store.
pub fn redis_key(item: &str) -> String {
    format!("hd:{item}")
}

/// One write of `item` to `r`.
pub fn write_item(r: &Resource, item: &str) -> Outcome {
    let v = plan::value_of(item);
    match r.kind {
        Kind::Redis => {
            let k = redis_key(item);
            match net::redis(&r.addr, &[b"SET", k.as_bytes(), v.as_bytes()]) {
                Net::Fail(e) => Outcome::Fail(e),
                Net::Unknown(e) => Outcome::Unknown(e),
                Net::Answer(Resp::Simple(s)) if s == "OK" => match r.ack {
                    Ack::Reply => Outcome::Ack(item.into()),
                    // the SET is in memory: without the snapshot's answer it may or may not last
                    Ack::Save => save(&r.addr, item),
                },
                Net::Answer(Resp::Error(e)) => Outcome::Fail(e),
                Net::Answer(a) => Outcome::Unknown(format!("SET answered {a:?}")),
            }
        }
        Kind::Http => {
            let w = r.write.as_ref().expect("checked by the parser");
            let path = plan::fill(&w.path, item, "");
            let body = plan::fill(&w.body, item, "");
            match net::http(&r.addr, &w.method, &path, &r.headers, &body) {
                Net::Fail(e) => Outcome::Fail(e),
                Net::Unknown(e) => Outcome::Unknown(e),
                Net::Answer(a) if a.status / 100 == 2 => match &r.sid {
                    Sid::Client => Outcome::Ack(item.into()),
                    Sid::Json(f) => match net::json_field(&a.text(), f) {
                        Some(s) => Outcome::Ack(s),
                        None => Outcome::Unknown(format!(
                            "{} {path} answered {} without the field {f}",
                            w.method, a.status
                        )),
                    },
                    Sid::Location => match a.header("location") {
                        Some(l) => Outcome::Ack(
                            l.trim_end_matches('/')
                                .rsplit('/')
                                .next()
                                .unwrap_or(l)
                                .to_string(),
                        ),
                        None => Outcome::Unknown(format!(
                            "{} {path} answered {} without a Location header",
                            w.method, a.status
                        )),
                    },
                },
                // the server refused the request before it took effect
                Net::Answer(a) if a.status / 100 == 4 => {
                    Outcome::Fail(format!("{} {path}: {}", w.method, a.status))
                }
                Net::Answer(a) => Outcome::Unknown(format!("{} {path}: {}", w.method, a.status)),
            }
        }
    }
}

/// SAVE after a write, tried again while another save runs (a server answers an error then):
/// the first `+OK` acknowledges the write, because that snapshot was taken after it.
fn save(addr: &str, item: &str) -> Outcome {
    let mut last = String::new();
    for _ in 0..20 {
        match net::redis(addr, &[b"SAVE"]) {
            Net::Answer(Resp::Simple(s)) if s == "OK" => return Outcome::Ack(item.into()),
            Net::Answer(Resp::Error(e)) => last = format!("SAVE answered {e}"),
            Net::Answer(a) => return Outcome::Unknown(format!("SAVE answered {a:?}")),
            Net::Fail(e) | Net::Unknown(e) => return Outcome::Unknown(format!("SAVE: {e}")),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Outcome::Unknown(last)
}

/// What a read of an item found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Yes,
    /// The system answered, and the item or its value is not there.
    No(String),
    /// No answer to judge by.
    NoAnswer(String),
}

/// One read of `item` (system id `sid`) at `addr` (the resource's own, or a replica's).
pub fn read_item(r: &Resource, addr: &str, item: &str, sid: &str) -> Found {
    let v = plan::value_of(item);
    match r.kind {
        Kind::Redis => match net::redis(addr, &[b"GET", redis_key(item).as_bytes()]) {
            Net::Answer(Resp::Bulk(Some(b))) if b == v.as_bytes() => Found::Yes,
            Net::Answer(Resp::Bulk(Some(b))) => Found::No(format!(
                "another value: {}",
                String::from_utf8_lossy(&b)
                    .chars()
                    .take(40)
                    .collect::<String>()
            )),
            Net::Answer(Resp::Bulk(None)) => Found::No("no such key".into()),
            Net::Answer(Resp::Error(e)) => Found::NoAnswer(e),
            Net::Answer(a) => Found::NoAnswer(format!("GET answered {a:?}")),
            Net::Fail(e) | Net::Unknown(e) => Found::NoAnswer(e),
        },
        Kind::Http => {
            let path = plan::fill(r.read.as_deref().unwrap_or("/"), item, sid);
            let want = plan::fill(&r.expect, item, sid);
            match net::http(addr, "GET", &path, &r.headers, "") {
                Net::Answer(a) if a.status / 100 == 2 && a.text().contains(&want) => Found::Yes,
                Net::Answer(a) if a.status / 100 == 2 => {
                    Found::No(format!("GET {path} answered {} without {want}", a.status))
                }
                Net::Answer(a) if a.status == 404 || a.status == 410 => {
                    Found::No(format!("GET {path}: {}", a.status))
                }
                Net::Answer(a) => Found::NoAnswer(format!("GET {path}: {}", a.status)),
                Net::Fail(e) | Net::Unknown(e) => Found::NoAnswer(e),
            }
        }
    }
}

/// The last outcome of every item, and the system ids, from `$HYDO_OUTCOMES`'s lines
/// (`<item> ack|failed|unknown`, and `<item>~<system id> ack` for an item with its own id).
pub fn outcomes(text: &str) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut o = BTreeMap::new();
    let mut sids = BTreeMap::new();
    for l in text.lines() {
        let mut f = l.split_whitespace();
        let (Some(id), Some(out)) = (f.next(), f.next()) else {
            continue;
        };
        match id.split_once('~') {
            Some((item, sid)) => {
                sids.insert(item.to_string(), pct_decode(sid));
            }
            None => {
                o.insert(id.to_string(), out.to_string());
            }
        }
    }
    (o, sids)
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).to_string()
}

fn sid_word(s: &str) -> String {
    let mut o = String::new();
    for ch in s.chars() {
        if ch == '%' || ch == '=' || ch == '~' || ch.is_whitespace() {
            for b in ch.to_string().bytes() {
                o.push_str(&format!("%{b:02X}"));
            }
        } else {
            o.push(ch);
        }
    }
    o
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

fn cmd_write(p: &Plan, args: &[String], out: &mut dyn Write) -> i32 {
    let seed = env_u64("HYDO_SEED").unwrap_or(0);
    let entry = std::env::var("HYDO_CMD_ID")
        .ok()
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| std::process::id().to_string());
    let r = match args.iter().position(|a| a == "--resource") {
        Some(k) => match args.get(k + 1).and_then(|id| p.find(id)) {
            Some(r) => r,
            None => {
                let _ = writeln!(
                    out,
                    "hydo-drive: write --resource names no resource of the plan"
                );
                return 2;
            }
        },
        None => &p.resources[(seed % p.resources.len() as u64) as usize],
    };
    let item = plan::item_id(&r.id, &entry);
    let chan = item_enc(&r.id);
    record(&entry, "invoke", "send", &[chan.clone(), item_enc(&item)]);
    let o = write_item(r, &item);
    match &o {
        Outcome::Ack(sid) => {
            record(
                &entry,
                "ok",
                "send",
                &[chan, format!("{};o={}", item_enc(&item), item_enc(sid))],
            );
            if sid != &item {
                append("HYDO_OUTCOMES", &format!("{item}~{} ack", sid_word(sid)));
            }
            append("HYDO_OUTCOMES", &format!("{item} ack"));
            append("HYDO_ACKED", &item);
            let _ = writeln!(out, "hydo-drive: {item} acknowledged");
            0
        }
        Outcome::Fail(e) => {
            record(&entry, "fail", "send", &[chan, item_enc(&item)]);
            append("HYDO_OUTCOMES", &format!("{item} failed"));
            let _ = writeln!(out, "hydo-drive: {item} failed: {e}");
            1
        }
        Outcome::Unknown(e) => {
            record(&entry, "info", "send", &[chan, item_enc(&item)]);
            append("HYDO_OUTCOMES", &format!("{item} unknown"));
            let _ = writeln!(out, "hydo-drive: {item} unknown: {e}");
            1
        }
    }
}

fn outcomes_file() -> String {
    std::env::var("HYDO_OUTCOMES")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default()
}

/// The items to read back, by resource: (item, acknowledged, system id).
fn items(p: &Plan) -> BTreeMap<String, Vec<(String, bool, String)>> {
    let (o, sids) = outcomes(&outcomes_file());
    let mut by: BTreeMap<String, Vec<(String, bool, String)>> = BTreeMap::new();
    for (item, out) in o {
        let rid = plan::resource_of(&item);
        if p.find(rid).is_none() || (out != "ack" && out != "unknown") {
            continue;
        }
        let sid = sids.get(&item).cloned().unwrap_or_else(|| item.clone());
        by.entry(rid.to_string())
            .or_default()
            .push((item, out == "ack", sid));
    }
    by
}

fn cmd_readback(p: &Plan, out: &mut dyn Write) -> i32 {
    let by = items(p);
    let deadline = Instant::now() + Duration::from_secs(p.settle_s);
    let (mut judged, mut lost, mut unread) = (0usize, 0usize, 0usize);
    let mut proc_n = 900_000u64;
    for (rid, list) in &by {
        let r = p.find(rid).expect("filtered");
        // every item is read until it is found or the deadline passes
        let mut state: Vec<Found> = vec![Found::NoAnswer("not read".into()); list.len()];
        loop {
            for (k, (item, _, sid)) in list.iter().enumerate() {
                if state[k] != Found::Yes {
                    state[k] = read_item(r, &r.addr, item, sid);
                }
            }
            if state.iter().all(|s| *s == Found::Yes) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        let chan = item_enc(rid);
        for chunk in list.iter().zip(state.iter()).collect::<Vec<_>>().chunks(25) {
            let answered: Vec<_> = chunk
                .iter()
                .filter(|(_, s)| !matches!(s, Found::NoAnswer(_)))
                .collect();
            let silent: Vec<_> = chunk
                .iter()
                .filter(|(_, s)| matches!(s, Found::NoAnswer(_)))
                .collect();
            if !answered.is_empty() {
                proc_n += 1;
                let pr = proc_n.to_string();
                let mut a = vec![chan.clone()];
                a.extend(answered.iter().map(|((i, _, _), _)| item_enc(i)));
                record(&pr, "invoke", "status", &a);
                let mut c = vec![chan.clone()];
                for ((item, acked, sid), s) in &answered {
                    judged += 1;
                    let t = match s {
                        Found::Yes => "s=ok;f=1".to_string(),
                        Found::No(why) => {
                            if *acked {
                                lost += 1;
                                let _ = writeln!(out, "hydo-drive: {item} (system id {sid}) was acknowledged and is not there: {why}");
                                "s=ok;f=0".to_string()
                            } else {
                                "s=fail;f=0".to_string()
                            }
                        }
                        Found::NoAnswer(_) => unreachable!(),
                    };
                    c.push(format!("{};o={};{t}", item_enc(item), item_enc(sid)));
                }
                record(&pr, "ok", "status", &c);
            }
            if !silent.is_empty() {
                proc_n += 1;
                let pr = proc_n.to_string();
                let mut a = vec![chan.clone()];
                a.extend(silent.iter().map(|((i, _, _), _)| item_enc(i)));
                record(&pr, "invoke", "status", &a);
                record(&pr, "info", "status", &a);
                for ((item, _, _), s) in &silent {
                    unread += 1;
                    if let Found::NoAnswer(e) = s {
                        let _ = writeln!(out, "hydo-drive: {item} could not be read: {e}");
                    }
                }
            }
        }
    }
    let total: usize = by.values().map(Vec::len).sum();
    let _ = writeln!(
        out,
        "hydo-drive: read back {judged} of {total} items: {lost} acknowledged items missing, {unread} without an answer"
    );
    0
}

fn cmd_replicas(p: &Plan, out: &mut dyn Write) -> i32 {
    let by = items(p);
    let mut worst = 0;
    for r in p.resources.iter().filter(|r| !r.replicas.is_empty()) {
        let list = by.get(&r.id).cloned().unwrap_or_default();
        // what the primary holds now
        let mut held = Vec::new();
        for (item, _, sid) in &list {
            match read_item(r, &r.addr, item, sid) {
                Found::Yes => held.push((item.clone(), sid.clone())),
                Found::No(_) => {}
                Found::NoAnswer(e) => {
                    let _ = writeln!(
                        out,
                        "hydo-drive: the primary {} does not answer: {e}",
                        r.addr
                    );
                    return 2;
                }
            }
        }
        for rep in &r.replicas {
            let mut lacks = Vec::new();
            for (item, sid) in &held {
                if read_item(r, rep, item, sid) != Found::Yes {
                    lacks.push(item.clone());
                }
            }
            if !lacks.is_empty() {
                let _ = writeln!(out, "hydo-drive: {rep} lacks {}", lacks.join(" "));
                let _ = writeln!(
                    out,
                    "hydo-drive: a replica of {} lacks {} of {} items that the primary holds",
                    r.id,
                    lacks.len(),
                    held.len()
                );
                worst = 1;
            }
        }
    }
    if worst == 0 {
        let _ = writeln!(
            out,
            "hydo-drive: every replica holds what its primary holds"
        );
    }
    worst
}

fn probe(r: &Resource, tag: &str) -> Result<(), String> {
    let item = plan::item_id(&r.id, tag);
    match write_item(r, &item) {
        Outcome::Ack(sid) => {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match read_item(r, &r.addr, &item, &sid) {
                    Found::Yes => return Ok(()),
                    f if Instant::now() >= deadline => {
                        return Err(format!("the read does not show the write: {f:?}"))
                    }
                    _ => std::thread::sleep(Duration::from_millis(500)),
                }
            }
        }
        Outcome::Fail(e) => Err(format!("the write failed: {e}")),
        Outcome::Unknown(e) => Err(format!("the write got no clear answer: {e}")),
    }
}

fn cmd_serves(p: &Plan, out: &mut dyn Write) -> i32 {
    let tag = format!("probe{}", now_ns().replace('-', "0"));
    for r in &p.resources {
        if let Err(e) = probe(r, &tag) {
            let _ = writeln!(
                out,
                "hydo-drive: {} ({}) does not serve writes yet: {e}",
                r.id, r.addr
            );
            return 1;
        }
    }
    let _ = writeln!(out, "hydo-drive: every resource takes a write and shows it");
    0
}

fn cmd_init(p: &Plan, args: &[String], out: &mut dyn Write) -> i32 {
    let wait = args
        .iter()
        .position(|a| a == "--wait")
        .and_then(|k| args.get(k + 1))
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60);
    let deadline = Instant::now() + Duration::from_secs(wait);
    for r in &p.resources {
        for s in &r.setup {
            loop {
                let path = plan::fill(&s.path, "setup", "");
                match net::http(&r.addr, &s.method, &path, &r.headers, &s.body) {
                    Net::Answer(a) if a.status / 100 == 2 || a.status == 409 => break,
                    Net::Answer(a) if a.status / 100 == 4 => {
                        let line = format!(
                            "plan: resource {}: setup {} {path} answered {}: {}; fix its `setup` line in hydo/workload/helper_drive.conf",
                            r.id,
                            s.method,
                            a.status,
                            a.text().chars().take(160).collect::<String>()
                        );
                        say(&line);
                        let _ = writeln!(out, "hydo-drive: {line}");
                        return 3;
                    }
                    other => {
                        if Instant::now() >= deadline {
                            let _ =
                                writeln!(out, "hydo-drive: setup {} {path}: {other:?}", s.method);
                            return 2;
                        }
                        std::thread::sleep(Duration::from_millis(1000));
                    }
                }
            }
        }
        loop {
            match probe(r, "trial") {
                Ok(()) => break,
                Err(e) => {
                    // a server that does not answer yet is waited for; an answer that refuses
                    // the plan is the plan's mistake, said in one line
                    let refused = r.kind == Kind::Http
                        && (e.starts_with("the write failed: ") && e.contains(" /")
                            || e.starts_with("the read does not show"));
                    if refused || Instant::now() >= deadline {
                        let what = if r.guess { "the guessed " } else { "" };
                        let line = format!(
                            "plan: resource {} ({}): {e}; {what}`write`, `sid` or `read` line of hydo/workload/helper_drive.conf needs a person",
                            r.id, r.addr
                        );
                        say(&line);
                        let _ = writeln!(out, "hydo-drive: {line}");
                        return 3;
                    }
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
        }
        let _ = writeln!(out, "hydo-drive: {} takes a write and shows it", r.id);
    }
    0
}

fn cmd_ready(args: &[String]) -> i32 {
    let (Some(kind), Some(addr)) = (args.first(), args.get(1)) else {
        return 2;
    };
    match kind.as_str() {
        "redis" => match net::redis(addr, &[b"PING"]) {
            Net::Answer(Resp::Simple(s)) if s == "PONG" => 0,
            _ => 1,
        },
        // with a path, a 2xx answer of it; without, any answer of `/`
        "http" => match args.get(2) {
            Some(path) => match net::http(addr, "GET", path, &[], "") {
                Net::Answer(a) if a.status / 100 == 2 => 0,
                _ => 1,
            },
            None => match net::http(addr, "GET", "/", &[], "") {
                Net::Answer(_) => 0,
                _ => 1,
            },
        },
        _ => 2,
    }
}

/// The program.
pub fn main_with(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let first = args.first().map(String::as_str).unwrap_or("");
    if matches!(first, "" | "-h" | "--help" | "help") {
        let _ = write!(err, "{USAGE}");
        return if first.is_empty() { 2 } else { 0 };
    }
    if first == "ready" {
        return cmd_ready(&args[1..]);
    }
    let p = match load() {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "hydo-drive: {e}");
            return 2;
        }
    };
    match first {
        "write" => cmd_write(&p, &args[1..], out),
        "readback" => cmd_readback(&p, out),
        "replicas" => cmd_replicas(&p, out),
        "serves" => cmd_serves(&p, out),
        "init" => cmd_init(&p, &args[1..], out),
        "config" => {
            let _ = writeln!(out, "{p:#?}");
            0
        }
        _ => {
            let _ = write!(err, "{USAGE}");
            2
        }
    }
}
