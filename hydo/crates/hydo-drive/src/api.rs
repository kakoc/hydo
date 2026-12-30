//! Milestone 571 (tentative number): the consistency workload of an app's own HTTP API
//! (docs/design/api-consistency.md; the checker is hydo-history's `api` module, the check
//! `type: api-consistency`).
//!
//! - `hydo-drive api [--resource <id>]`: one session. Its process `<entry>.0` creates the plan's
//!   `objects`, then `clients` threads each send `operations` requests to them with a pause
//!   between: reads of one object, updates (with the version they read when the plan has a
//!   `version` line), reads of the list, creates of new objects and deletes. Every request is
//!   two records of the history `api.<resource>`, one before it leaves and one when its answer
//!   comes, so the host knows which requests overlapped. Each value is unique
//!   (`hydo-<object>-e<session>c<client>w<n>`), so a read names the write it saw.
//! - `hydo-drive api-final [--resource <id>]`: the check's `final:`. After the faults heal it
//!   reads every object that a session made (kept in `$HYDO_OUTCOMES` as `&<object>~<id> api`,
//!   so a power cut carries them), as the process `final`, then the list once it agrees or the
//!   plan's `settle` passes.
//!
//! The records (one `write()` each, to the console):
//!
//! ```text
//! create <object> <value>            ok: create <object> <value>[@<version>]
//! update <object> <value> [if=<v>]   ok: update <object> <value>[@<version>] [if=<v>]
//! get <object>                       ok: get <object> <value>[@<version>] | nil
//! delete <object>                    ok: delete <object>
//! list                               ok: list <object>=<value> ... (the session's objects)
//! ```
//!
//! An answer `2xx` is `ok`, a refusal (`4xx`) `fail` (it had no effect), a read's `404` or `410`
//! is `ok ... nil`, and anything else (a `5xx`, a timeout, an answer whose value cannot be
//! read) `info`: its outcome is unknown.

use super::{
    append, body_refusal, emit, now_ns, outcomes_file, pct_decode, say, send, sid_word, Plan,
};
use crate::net::{Answer, Net};
use crate::ops;
use crate::plan::{self, Req, Resource, Sid, Version};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The history of a resource's consistency workload.
pub fn history(r: &Resource) -> String {
    format!("api.{}", r.id)
}

/// One object of a session: its item name, the system's id, and whether a delete was sent.
#[derive(Debug, Clone)]
struct Obj {
    item: String,
    sid: String,
    deleted: bool,
}

/// A token of a record: percent-encoded as hydo-history reads it (`%`, spaces, `@`, `=`).
pub fn tok(s: &str) -> String {
    if s.is_empty() {
        return "%".into();
    }
    if s == "nil" {
        return "%6Eil".into();
    }
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        let c = ch as u32;
        if ch == '%' || c <= 0x20 || c == 0x7f || "@=,[]:".contains(ch) {
            for b in ch.to_string().bytes() {
                o.push_str(&format!("%{b:02X}"));
            }
        } else {
            o.push(ch);
        }
    }
    o
}

fn rec(hist: &str, proc_: &str, typ: &str, f: &str, args: &[String]) {
    let mut s = format!("HYDO-HIST {hist} {proc_} {typ} {} {f}", now_ns());
    for a in args {
        s.push(' ');
        s.push_str(a);
    }
    s.push('\n');
    emit(&s);
}

/// A value with its version as one token.
fn with_ver(v: &str, ver: &Option<String>) -> String {
    match ver {
        Some(x) => format!("{}@{}", tok(v), tok(x)),
        None => tok(v),
    }
}

/// A template with the object, its value, its system id, its version and the kept names.
pub fn fill(t: &str, item: &str, value: &str, sid: &str, ver: &str) -> String {
    let t = t
        .replace("{id}", item)
        .replace("{v}", value)
        .replace("{sid}", sid)
        .replace("{ver}", ver);
    plan::fill_vars(&t, &ops::vars())
}

/// The value of an object in an answer: the plan's `field`, else the one value of the object
/// in the text (`hydo-<object>-<word>`). None: no value, or several.
pub fn value_in(text: &str, item: &str, field: Option<&str>) -> Option<String> {
    if let Some(f) = field {
        return ops::field(text, f);
    }
    let vs = values_in(text, item);
    if vs.len() == 1 {
        vs.into_iter().next()
    } else {
        None
    }
}

/// Every value of an object in a text, in order, each once.
pub fn values_in(text: &str, item: &str) -> Vec<String> {
    let pre = format!("hydo-{item}-");
    let mut out: Vec<String> = Vec::new();
    let mut from = 0;
    while let Some(k) = text[from..].find(&pre) {
        let at = from + k + pre.len();
        let w: String = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        from = at;
        if w.is_empty() {
            continue;
        }
        let v = format!("{pre}{w}");
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// The version of an answer, by the plan's `version` line.
fn version_of(r: &Resource, a: &Answer) -> Option<String> {
    match r.api.version.as_ref()? {
        Version::Header(h) => a.header(h).map(str::to_string),
        Version::Json(p) => ops::field(&a.text(), p),
    }
    .filter(|v| !v.is_empty())
}

/// What one request ended as.
enum End {
    Ok(Answer),
    /// A refusal (`4xx`): it had no effect.
    Fail(String),
    Unknown(String),
}

fn request(r: &Resource, q: &Req, path: &str, body: &str, extra: &[(String, String)]) -> End {
    let mut h = q.headers(&[]);
    h.extend(extra.iter().cloned());
    match send(r, &q.method, path, &h, body.as_bytes()) {
        Net::Fail(e) => End::Fail(e),
        Net::Unknown(e) => End::Unknown(e),
        Net::Answer(a) if a.status / 100 == 2 => match body_refusal(&a.text()) {
            Some(why) => End::Fail(format!(
                "{} {path}: {} with a refusal ({why})",
                q.method, a.status
            )),
            None => End::Ok(a),
        },
        Net::Answer(a) if a.status / 100 == 4 => End::Fail(format!(
            "{} {path}: {} {}",
            q.method,
            a.status,
            a.text().chars().take(100).collect::<String>()
        )),
        Net::Answer(a) => End::Unknown(format!("{} {path}: {}", q.method, a.status)),
    }
}

/// The resource's read of one object as a request.
fn read_req(r: &Resource) -> Req {
    let st = &r.reads[0];
    Req {
        method: st.method.clone(),
        path: st.path.clone(),
        body: st.body.clone(),
        signed: true,
        keep: Vec::new(),
        form: false,
    }
}

/// Reads one object: `Ok(Some((value, version)))`, `Ok(None)` for no object (`404`, `410`),
/// `Err` an unknown outcome.
fn get(r: &Resource, o: &Obj) -> Result<Option<(String, Option<String>)>, String> {
    let q = read_req(r);
    let path = fill(&q.path, &o.item, "", &o.sid, "");
    let body = fill(&q.body, &o.item, "", &o.sid, "");
    let extra: Vec<(String, String)> = if body.is_empty() {
        Vec::new()
    } else {
        vec![("Content-Type".into(), "application/json".into())]
    };
    match send(r, &q.method, &path, &extra, body.as_bytes()) {
        Net::Answer(a) if a.status == 404 || a.status == 410 => Ok(None),
        Net::Answer(a) if a.status / 100 == 2 => {
            match value_in(&a.text(), &o.item, r.api.field.as_deref()) {
                Some(v) => Ok(Some((v, version_of(r, &a)))),
                None => Err(format!(
                    "GET {path}: {} without one value of {}",
                    a.status, o.item
                )),
            }
        }
        Net::Answer(a) => Err(format!("{} {path}: {}", q.method, a.status)),
        Net::Fail(e) | Net::Unknown(e) => Err(e),
    }
}

/// The system id of a create's answer.
fn sid_of(r: &Resource, item: &str, a: &Answer) -> Option<String> {
    match &r.sid {
        Sid::Client => Some(item.to_string()),
        Sid::Json(f) => ops::field(&a.text(), f),
        Sid::Location => a.header("location").map(|l| {
            l.trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(l)
                .to_string()
        }),
    }
}

/// A small generator of numbers, the same for the same seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// The shared state of a session's clients.
struct Session {
    r: Resource,
    hist: String,
    entry: String,
    objs: Mutex<Vec<Obj>>,
    made: Mutex<u32>,
}

impl Session {
    fn keep(&self, o: &Obj) {
        append(
            "HYDO_OUTCOMES",
            &format!("&{}~{} api", o.item, sid_word(&o.sid)),
        );
    }

    /// Creates one object; Some when the system acknowledged it with its id.
    fn create(&self, proc_: &str, item: &str, value: &str) -> Option<Obj> {
        let r = &self.r;
        let w = r.write.as_ref()?;
        let path = fill(&w.path, item, value, "", "");
        let body = fill(&w.body, item, value, "", "");
        rec(
            &self.hist,
            proc_,
            "invoke",
            "create",
            &[tok(item), tok(value)],
        );
        match request(r, w, &path, &body, &[]) {
            End::Ok(a) => match sid_of(r, item, &a) {
                Some(sid) => {
                    let ver = version_of(r, &a);
                    rec(
                        &self.hist,
                        proc_,
                        "ok",
                        "create",
                        &[tok(item), with_ver(value, &ver)],
                    );
                    let o = Obj {
                        item: item.to_string(),
                        sid,
                        deleted: false,
                    };
                    self.keep(&o);
                    Some(o)
                }
                None => {
                    rec(
                        &self.hist,
                        proc_,
                        "info",
                        "create",
                        &[tok(item), tok(value)],
                    );
                    None
                }
            },
            End::Fail(e) => {
                rec(
                    &self.hist,
                    proc_,
                    "fail",
                    "create",
                    &[tok(item), tok(value)],
                );
                say(&format!("api: create of {item} failed: {e}"));
                None
            }
            End::Unknown(e) => {
                rec(
                    &self.hist,
                    proc_,
                    "info",
                    "create",
                    &[tok(item), tok(value)],
                );
                say(&format!("api: create of {item} has no clear answer: {e}"));
                None
            }
        }
    }

    fn get(&self, proc_: &str, o: &Obj) -> Option<Option<(String, Option<String>)>> {
        rec(&self.hist, proc_, "invoke", "get", &[tok(&o.item)]);
        match get(&self.r, o) {
            Ok(Some((v, ver))) => {
                rec(
                    &self.hist,
                    proc_,
                    "ok",
                    "get",
                    &[tok(&o.item), with_ver(&v, &ver)],
                );
                Some(Some((v, ver)))
            }
            Ok(None) => {
                rec(
                    &self.hist,
                    proc_,
                    "ok",
                    "get",
                    &[tok(&o.item), "nil".into()],
                );
                Some(None)
            }
            Err(_) => {
                rec(&self.hist, proc_, "info", "get", &[tok(&o.item)]);
                None
            }
        }
    }

    fn update(&self, proc_: &str, o: &Obj, value: &str) {
        let r = &self.r;
        let Some(u) = r.api.update.as_ref() else {
            return;
        };
        // the app claims versions: the update names the version this client read
        let ver = if r.api.version.is_some() {
            match self.get(proc_, o) {
                Some(Some((_, Some(ver)))) => Some(ver),
                _ => return,
            }
        } else {
            None
        };
        let vs = ver.clone().unwrap_or_default();
        let path = fill(&u.path, &o.item, value, &o.sid, &vs);
        let body = fill(&u.body, &o.item, value, &o.sid, &vs);
        let mut extra: Vec<(String, String)> = Vec::new();
        if let (Some(Version::Header(_)), Some(v)) = (&r.api.version, &ver) {
            extra.push(("If-Match".into(), v.clone()));
        }
        let named: Vec<String> = ver.iter().map(|v| format!("if={}", tok(v))).collect();
        let mut args = vec![tok(&o.item), tok(value)];
        args.extend(named.iter().cloned());
        // no update leaves after the object's delete left: the check and the record under the
        // lock that the delete takes too; a delete of another session (`apidel` in
        // $HYDO_OUTCOMES) counts as well
        {
            let Ok(g) = self.objs.lock() else {
                return;
            };
            if g.iter().any(|x| x.item == o.item && x.deleted)
                || outcomes_file()
                    .lines()
                    .any(|l| l.starts_with(&format!("&{}~", o.item)) && l.ends_with(" apidel"))
            {
                return;
            }
            rec(&self.hist, proc_, "invoke", "update", &args);
        }
        match request(r, u, &path, &body, &extra) {
            End::Ok(a) => {
                let nv = version_of(r, &a);
                let mut args = vec![tok(&o.item), with_ver(value, &nv)];
                args.extend(named);
                rec(&self.hist, proc_, "ok", "update", &args);
            }
            End::Fail(_) => rec(&self.hist, proc_, "fail", "update", &args),
            End::Unknown(_) => rec(&self.hist, proc_, "info", "update", &args),
        }
    }

    fn delete(&self, proc_: &str, o: &Obj) {
        let r = &self.r;
        let Some(d) = r.api.delete.as_ref() else {
            return;
        };
        let path = fill(&d.path, &o.item, "", &o.sid, "");
        let body = fill(&d.body, &o.item, "", &o.sid, "");
        {
            let Ok(mut g) = self.objs.lock() else {
                return;
            };
            match g.iter_mut().find(|x| x.item == o.item) {
                Some(x) if !x.deleted => x.deleted = true,
                _ => return,
            }
            rec(&self.hist, proc_, "invoke", "delete", &[tok(&o.item)]);
            // later sessions send no update to it
            append(
                "HYDO_OUTCOMES",
                &format!("&{}~{} apidel", o.item, sid_word(&o.sid)),
            );
        }
        let t = match request(r, d, &path, &body, &[]) {
            End::Ok(_) => "ok",
            End::Fail(_) => "fail",
            End::Unknown(_) => "info",
        };
        rec(&self.hist, proc_, t, "delete", &[tok(&o.item)]);
    }

    /// One read of the list: each object of `objs` that it shows, with its value.
    fn list(&self, proc_: &str, objs: &[Obj]) -> Option<Vec<String>> {
        let li = self.r.list.as_ref()?;
        let path = fill(&li.path, "list", "", "", "");
        rec(&self.hist, proc_, "invoke", "list", &[]);
        match send(&self.r, "GET", &path, &[], b"") {
            Net::Answer(a) if a.status / 100 == 2 => {
                let words = shown(&a.text(), objs);
                rec(&self.hist, proc_, "ok", "list", &words);
                Some(words)
            }
            _ => {
                rec(&self.hist, proc_, "info", "list", &[]);
                None
            }
        }
    }

    fn client(&self, k: u32, seed: u64) {
        let r = &self.r;
        let proc_ = format!("{}.{k}", self.entry);
        let mut rng = Rng(seed ^ ((k as u64) << 32) ^ 0x5eed);
        let mut n = 0u32;
        for _ in 0..r.api.ops {
            std::thread::sleep(Duration::from_millis(r.api.pause_ms));
            let objs = self.objs.lock().map(|g| g.clone()).unwrap_or_default();
            if objs.is_empty() {
                return;
            }
            let pick = objs[rng.below(objs.len())].clone();
            let live: Vec<Obj> = objs.iter().filter(|o| !o.deleted).cloned().collect();
            let roll = rng.below(100);
            if roll < 40 || (roll < 72 && (live.is_empty() || r.api.update.is_none())) {
                self.get(&proc_, &pick);
            } else if roll < 72 {
                let o = &live[rng.below(live.len())];
                n += 1;
                let v = format!("hydo-{}-e{}c{k}w{n}", o.item, self.entry);
                self.update(&proc_, o, &v);
            } else if roll < 84 && r.list.is_some() {
                self.list(&proc_, &objs);
            } else if roll < 92 {
                // a new object, up to three times the first number
                let m = {
                    let Ok(mut g) = self.made.lock() else {
                        return;
                    };
                    if *g >= r.api.objects * 3 {
                        None
                    } else {
                        *g += 1;
                        Some(*g)
                    }
                };
                match m {
                    Some(m) => {
                        let item = format!("{}-{}o{}", r.id, self.entry, m - 1);
                        let v = format!("hydo-{item}-c{k}w0");
                        if let Some(o) = self.create(&proc_, &item, &v) {
                            if let Ok(mut g) = self.objs.lock() {
                                g.push(o);
                            }
                        }
                    }
                    None => {
                        self.get(&proc_, &pick);
                    }
                }
            } else if r.api.delete.is_some() && live.len() > 1 {
                // at most half of the objects are deleted; no update is sent to an object
                // after its delete was sent
                let deleted = objs.len() - live.len();
                if deleted * 2 >= objs.len() {
                    self.get(&proc_, &pick);
                    continue;
                }
                let o = live[rng.below(live.len())].clone();
                self.delete(&proc_, &o);
            } else {
                self.get(&proc_, &pick);
            }
        }
    }
}

/// The objects of `objs` that a list's text shows: `<object>=<value>`, or `<object>=?` when it
/// shows the object's id but not one value.
fn shown(text: &str, objs: &[Obj]) -> Vec<String> {
    let mut words = Vec::new();
    for o in objs {
        let vs = values_in(text, &o.item);
        if vs.len() == 1 {
            words.push(format!("{}={}", tok(&o.item), tok(&vs[0])));
        } else if !vs.is_empty() {
            words.push(format!("{}=?", tok(&o.item)));
        } else if o.sid.len() >= 6 && text.contains(&format!("\"{}\"", o.sid)) {
            // a long id in quotes, not a number that any count may equal
            words.push(format!("{}=?", tok(&o.item)));
        }
    }
    words
}

fn resource<'a>(p: &'a Plan, args: &[String], out: &mut dyn Write) -> Option<&'a Resource> {
    let r = match args.iter().position(|a| a == "--resource") {
        Some(k) => args.get(k + 1).and_then(|id| p.find(id)),
        None => p
            .resources
            .iter()
            .find(|r| r.api.update.is_some() || r.api.delete.is_some()),
    };
    match r {
        Some(r) if r.kind == plan::Kind::Http => Some(r),
        _ => {
            let _ = writeln!(
                out,
                "hydo-drive: api needs an HTTP resource of the plan (--resource <id>), with `update` or `delete` lines"
            );
            None
        }
    }
}

/// `hydo-drive api`: one session of the consistency workload.
pub fn cmd_api(p: &Plan, args: &[String], out: &mut dyn Write) -> i32 {
    let Some(r) = resource(p, args, out) else {
        return 2;
    };
    if r.write
        .as_ref()
        .is_some_and(|w| plan::multipart_parts(&w.body).is_some())
    {
        let _ = writeln!(
            out,
            "hydo-drive: api: resource {} writes a multipart form; the consistency workload sends JSON or form bodies",
            r.id
        );
        return 2;
    }
    let entry = std::env::var("HYDO_CMD_ID")
        .ok()
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| std::process::id().to_string());
    let seed = std::env::var("HYDO_SEED")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0)
        ^ crate::bits::seed_of(&format!("{}-{entry}", r.id));
    let s = Arc::new(Session {
        r: r.clone(),
        hist: history(r),
        entry: entry.clone(),
        objs: Mutex::new(Vec::new()),
        made: Mutex::new(r.api.objects),
    });
    let setup = format!("{entry}.0");
    for k in 0..r.api.objects {
        let item = format!("{}-{entry}o{k}", r.id);
        let v = format!("hydo-{item}-c0w0");
        if let Some(o) = s.create(&setup, &item, &v) {
            if let Ok(mut g) = s.objs.lock() {
                g.push(o);
            }
        }
    }
    // the objects of earlier sessions too, as other clients of an app read and change what
    // others made: up to `objects` of the newest that no session deleted
    let earlier = live_kept(&outcomes_file(), &r.id);
    if let Ok(mut g) = s.objs.lock() {
        let skip = earlier.len().saturating_sub(r.api.objects as usize);
        for (item, sid) in earlier.into_iter().skip(skip) {
            if !g.iter().any(|o| o.item == item) {
                g.push(Obj {
                    item,
                    sid,
                    deleted: false,
                });
            }
        }
    }
    let made = s.objs.lock().map(|g| g.len()).unwrap_or(0);
    if made == 0 {
        let _ = writeln!(
            out,
            "hydo-drive: api: no create of resource {} was acknowledged",
            r.id
        );
        return 1;
    }
    let mut hs = Vec::new();
    for k in 1..=r.api.clients {
        let s = Arc::clone(&s);
        hs.push(std::thread::spawn(move || s.client(k, seed)));
    }
    for h in hs {
        let _ = h.join();
    }
    let _ = writeln!(
        out,
        "hydo-drive: api: session {entry} of resource {}: {} objects, {} clients",
        r.id,
        s.objs.lock().map(|g| g.len()).unwrap_or(0),
        r.api.clients
    );
    0
}

/// The objects of a resource that sessions made: `&<object>~<id> api` lines of
/// `$HYDO_OUTCOMES`, in order, each once.
pub fn kept(outcomes: &str, rid: &str) -> Vec<(String, String)> {
    let pre = format!("{rid}-");
    let mut out: Vec<(String, String)> = Vec::new();
    for l in outcomes.lines() {
        let mut f = l.split_whitespace();
        let (Some(w), Some("api")) = (f.next(), f.next()) else {
            continue;
        };
        let Some((item, sid)) = w.strip_prefix('&').and_then(|x| x.split_once('~')) else {
            continue;
        };
        if item.starts_with(&pre) && !out.iter().any(|(i, _)| i == item) {
            out.push((item.to_string(), pct_decode(sid)));
        }
    }
    out
}

/// The objects of [`kept`] without those whose delete a session sent (`&<object>~<id> apidel`).
pub fn live_kept(outcomes: &str, rid: &str) -> Vec<(String, String)> {
    let gone: Vec<&str> = outcomes
        .lines()
        .filter(|l| l.ends_with(" apidel"))
        .filter_map(|l| l.strip_prefix('&')?.split_once('~').map(|x| x.0))
        .collect();
    kept(outcomes, rid)
        .into_iter()
        .filter(|(i, _)| !gone.contains(&i.as_str()))
        .collect()
}

/// `hydo-drive api-final`: every object of the sessions, then the list, after the faults heal.
pub fn cmd_api_final(p: &Plan, args: &[String], out: &mut dyn Write) -> i32 {
    let Some(r) = resource(p, args, out) else {
        return 2;
    };
    let hist = history(r);
    let objs: Vec<Obj> = kept(&outcomes_file(), &r.id)
        .into_iter()
        .map(|(item, sid)| Obj {
            item,
            sid,
            deleted: false,
        })
        .collect();
    if objs.is_empty() {
        let _ = writeln!(
            out,
            "hydo-drive: api-final: no object of resource {} was made",
            r.id
        );
        return 0;
    }
    let deadline = Instant::now() + Duration::from_secs(p.settle_s);
    let s = Session {
        r: r.clone(),
        hist: hist.clone(),
        entry: "final".into(),
        objs: Mutex::new(Vec::new()),
        made: Mutex::new(0),
    };
    // each object until it answers (a service that starts again answers 5xx for a while)
    let mut found: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut unread = 0usize;
    for o in &objs {
        loop {
            match s.get("final", o) {
                Some(v) => {
                    found.insert(o.item.clone(), v.map(|x| x.0));
                    break;
                }
                None if Instant::now() < deadline => std::thread::sleep(Duration::from_secs(2)),
                None => {
                    unread += 1;
                    break;
                }
            }
        }
    }
    // the list, once it agrees with the reads or the settle passes; only that read is recorded
    if r.list.is_some() {
        let li = r.list.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        let path = fill(&li, "list", "", "", "");
        loop {
            let agrees = match send(r, "GET", &path, &[], b"") {
                Net::Answer(a) if a.status / 100 == 2 => {
                    let words = shown(&a.text(), &objs);
                    found.iter().all(|(item, v)| {
                        let w = words
                            .iter()
                            .find(|w| w.split_once('=').map(|x| x.0) == Some(&tok(item)));
                        match (v, w) {
                            (Some(v), Some(w)) => {
                                w.ends_with("=?") || w.ends_with(&format!("={}", tok(v)))
                            }
                            (None, None) => true,
                            _ => false,
                        }
                    })
                }
                _ => false,
            };
            if agrees || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        s.list("final", &objs);
    }
    let _ = writeln!(
        out,
        "hydo-drive: api-final: read {} objects of resource {} ({unread} without an answer)",
        objs.len() - unread,
        r.id
    );
    if unread > 0 {
        1
    } else {
        0
    }
}
