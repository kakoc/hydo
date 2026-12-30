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
//!   Milestone 566 (tentative number): for a resource with a `retry` line it first sends each
//!   write without a clear answer again with the same key (src/retry.rs), and writes each item's
//!   count of effects as `f=<count>`.
//! - `hydo-drive replicas`: an `eventually_` check, every replica holds what its primary holds.
//! - `hydo-drive serves`: an `eventually_` check, every resource takes a write and shows it.
//! - `hydo-drive init`: a `first_` command, the plan's setup requests, then one trial write and
//!   read per resource; a plan that the system refuses stops here with one plain line.
//! - `hydo-drive ready redis|http|nats|kafka|s3 <host:port>`: a readiness check.
//! - `hydo-drive api` and `hydo-drive api-final` (Milestone 571, tentative number): the
//!   consistency workload of an HTTP API, recorded in the history `api.<resource>` for the check
//!   `type: api-consistency` (src/api.rs).
//!
//! The drivers: a Redis-compatible store (RESP), an HTTP API (with a sign-in, multipart uploads
//! and chained reads), NATS JetStream, an S3-compatible store and Kafka (src/plan.rs has the
//! plan's lines). A SQL database is driven by hydo-sql, which `hydo onboard --auto` configures
//! beside this plan.

pub mod api;
pub mod bits;
pub mod json;
pub mod kafka;
pub mod nats;
pub mod net;
pub mod ops;
pub mod plan;
pub mod retry;
pub mod s3;
pub mod steps;

use net::{Answer, Net, Resp};
use plan::{Ack, Kind, Plan, Resource, Sid, Token};
use std::collections::BTreeMap;
use std::io::Write;
use std::time::{Duration, Instant};

pub const USAGE: &str = "hydo-drive: the ready-made client of `hydo onboard --auto` (hydo/onboard/MANIFEST.md, \"A client without code\")
  hydo-drive write [--resource <id>]     one write, recorded in the messages history drive
  hydo-drive readback                    the final read-back of every acknowledged write
  hydo-drive replicas                    every replica holds what its primary holds (eventually_)
  hydo-drive serves                      every resource takes a write and shows it (eventually_)
  hydo-drive init [--wait S]             the plan's setup, then a trial write and read per resource
  hydo-drive list                        one read of a collection's list, as a client makes it
  hydo-drive patch                       one partial update of the plan's `patch` line
  hydo-drive job                         one job that the API acknowledges before it is done
  hydo-drive jobs                        every acknowledged job has ended (eventually_)
  hydo-drive api [--resource <id>]       one session of concurrent clients that create, update,
                                         read, list and delete objects (history api.<id>)
  hydo-drive api-final [--resource <id>] every object of the sessions and the list, after the
                                         faults heal (the api-consistency check's final:)
  hydo-drive ready redis|http|nats|kafka|s3 <host:port> [/path]
                                         the server answers (an HTTP path: with 2xx)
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
        Kind::Http => http_write(r, item),
        Kind::Nats => {
            let (stream, _) = stream_of(r);
            match nats::request(&r.addr, &nats::subject(&stream, item), v.as_bytes()) {
                Net::Fail(e) => Outcome::Fail(e),
                Net::Unknown(e) => Outcome::Unknown(e),
                Net::Answer(m) => {
                    let t = String::from_utf8_lossy(&m.data).to_string();
                    match nats::api_error(&t) {
                        None if net::json_field(&t, "seq").is_some() => Outcome::Ack(item.into()),
                        None => Outcome::Unknown(format!("the publish answered {t}")),
                        Some(code) if code.starts_with('4') => {
                            Outcome::Fail(format!("the publish answered {t}"))
                        }
                        Some(_) => Outcome::Unknown(format!("the publish answered {t}")),
                    }
                }
            }
        }
        Kind::S3 => {
            let (bucket, keys) = s3_of(r);
            let body = bits::file_bytes(item, "x.txt");
            match s3::request(
                &r.addr,
                "PUT",
                &s3::key_path(&bucket, item),
                &body,
                &keys,
                &r.region,
            ) {
                Net::Fail(e) => Outcome::Fail(e),
                Net::Unknown(e) => Outcome::Unknown(e),
                Net::Answer(a) if a.status / 100 == 2 => Outcome::Ack(item.into()),
                Net::Answer(a) if a.status / 100 == 4 => Outcome::Fail(format!(
                    "PUT {}: {} {}",
                    s3::key_path(&bucket, item),
                    a.status,
                    a.text().chars().take(120).collect::<String>()
                )),
                Net::Answer(a) => Outcome::Unknown(format!("PUT: {}", a.status)),
            }
        }
        Kind::Kafka => {
            let (topic, _) = stream_of(r);
            match kafka::produce(&r.addr, &topic, item.as_bytes(), v.as_bytes()) {
                Net::Answer(off) => Outcome::Ack(off.to_string()),
                Net::Fail(e) => Outcome::Fail(e),
                Net::Unknown(e) => Outcome::Unknown(e),
            }
        }
    }
}

/// NATS's stream or Kafka's topic: the plan's, else `hydo` with one replica.
fn stream_of(r: &Resource) -> (String, u32) {
    r.stream.clone().unwrap_or(("hydo".into(), 1))
}

fn s3_of(r: &Resource) -> (String, (String, String)) {
    (
        r.bucket.clone().unwrap_or_else(|| "hydo".into()),
        r.keys.clone().unwrap_or_default(),
    )
}

// ---------------------------------------------------------------- HTTP sessions and bodies

fn state_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var("HYDO_DRIVE_STATE").unwrap_or_else(|_| "/tmp/hydo-drive".into()),
    )
}

/// The usual names of a session's token in a sign-in's answer, for `token auto`.
const TOKEN_FIELDS: &[&str] = &[
    "access_token",
    "accessToken",
    "token",
    "jwt",
    "id_token",
    "auth_token",
    "authToken",
    "session_token",
    "sessionToken",
];

/// Signs in with one `login` request: the session's headers, or whether the server answered
/// (a refusal) and why not.
fn login_with(r: &Resource, q: &plan::Req) -> Result<Vec<(String, String)>, (bool, String)> {
    let cookies_only = r
        .tokens
        .iter()
        .all(|t| matches!(t, Token::Cookie(_) | Token::Auto));
    // Milestone 575 (tentative number): the CSRF token that the sign-in sends, from its page,
    // and that page's cookies
    let (pre, pre_tok) = steps::fetch_csrf(r, false, &r.headers).map_err(|e| (false, e))?;
    // Milestone 503 (tentative number): a sign-in that sends a value which a `firstuser`
    // request kept (`{accesstoken}`: the access token of an app whose sign-up answers with one
    // and whose sign-in takes it, instead of a password)
    let vars = ops::vars();
    let (path, body) = (
        plan::fill_vars(&q.path, &vars),
        plan::fill_vars(&q.body, &vars),
    );
    let (path, body) = match &pre_tok {
        Some(t) => (path.replace(steps::CSRF, t), body.replace(steps::CSRF, t)),
        None => (path, body),
    };
    let mut hs = steps::filled_with(&r.headers, pre_tok.as_deref());
    steps::with_cookies(&mut hs, &pre);
    // Milestone 575 (tentative number): a multipart body
    let a = match steps::http_line(&r.addr, q, &hs, &path, &body) {
        Net::Answer(a) if a.status / 100 == 2 && body_refusal(&a.text()).is_some() => {
            return Err((
                true,
                format!(
                    "login {} {} answered {} with a refusal in its body: {}",
                    q.method,
                    q.path,
                    a.status,
                    a.text().chars().take(160).collect::<String>()
                ),
            ))
        }
        Net::Answer(a) if installer(&a).is_some() => {
            return Err((
                true,
                format!(
                    "login {} {}: {}",
                    q.method,
                    q.path,
                    installer(&a).unwrap_or_default()
                ),
            ))
        }
        Net::Answer(a) if a.status / 100 == 2 => a,
        // Milestone 445 (tentative number): a sign-in form that answers with a redirect and
        // its session cookie (Listmonk's `POST /admin/login`: 302 to the next page); the
        // redirect is not followed
        Net::Answer(a) if a.status / 100 == 3 && cookies_only => a,
        Net::Answer(a) => {
            return Err((
                a.status / 100 != 5,
                format!(
                    "login {} {} answered {}: {}",
                    q.method,
                    q.path,
                    a.status,
                    a.text().chars().take(160).collect::<String>()
                ),
            ))
        }
        Net::Fail(e) | Net::Unknown(e) => return Err((false, format!("login: {e}"))),
    };
    let bearer = |t: String| ("Authorization".to_string(), format!("Bearer {t}"));
    let cookie = |c: Option<&str>| -> Option<(String, String)> {
        let all: Vec<&str> = a
            .all("set-cookie")
            .iter()
            .filter_map(|v| v.split(';').next().map(str::trim))
            .filter(|f| {
                f.split_once('=')
                    .is_some_and(|(k, v)| !v.is_empty() && c.is_none_or(|c| k == c))
            })
            .collect();
        (!all.is_empty()).then(|| ("Cookie".to_string(), all.join("; ")))
    };
    let mut out = Vec::new();
    let refused = |e: String| (true, e);
    for tok in &r.tokens {
        out.push(match tok {
            Token::Json(p) => net::json_path(&a.text(), p)
                .map(bearer)
                .ok_or_else(|| refused(format!("login answered without the field {p}")))?,
            Token::JsonAs(p, h) => net::json_path(&a.text(), p)
                .map(|t| (h.clone(), t))
                .ok_or_else(|| refused(format!("login answered without the field {p}")))?,
            // Milestone 575 (tentative number): after a scheme word
            Token::JsonAsScheme(p, h, sc) => net::json_path(&a.text(), p)
                .map(|t| (h.clone(), format!("{sc} {t}")))
                .ok_or_else(|| refused(format!("login answered without the field {p}")))?,
            Token::Header(h) => a
                .header(h)
                .map(|t| bearer(t.trim().to_string()))
                .ok_or_else(|| refused(format!("login answered without the header {h}")))?,
            Token::Cookie(c) => cookie(Some(c))
                .ok_or_else(|| refused(format!("login answered without the cookie {c}")))?,
            // Milestone 493 (tentative number): a token in a usual field (at the top or under
            // `data`), else every cookie that the answer sets
            Token::Auto => {
                let text = a.text();
                let json = TOKEN_FIELDS
                    .iter()
                    .flat_map(|f| [f.to_string(), format!("data.{f}")])
                    .find_map(|p| {
                        net::json_path(&text, &p).filter(|t| t.len() >= 8 && !t.contains(' '))
                    });
                match json {
                    Some(t) => bearer(t),
                    None => cookie(None).ok_or_else(|| {
                        refused(format!(
                            "login answered {} without a token field or a cookie",
                            a.status
                        ))
                    })?,
                }
            }
        });
    }
    // Milestone 575 (tentative number): the CSRF page's cookies go with the session, and the
    // pages after the sign-in give the session's CSRF token
    steps::with_cookies(&mut out, &pre);
    let (post, post_tok) =
        steps::fetch_csrf(r, true, &with_session(&r.headers, &out)).map_err(refused)?;
    steps::with_cookies(&mut out, &post);
    if let Some(t) = post_tok.or(pre_tok) {
        out.push((steps::CSRF.to_string(), t));
    }
    Ok(out)
}

/// The `login` line that signed in last (`<resource>.signin` in the state folder).
fn chosen_login(r: &Resource) -> Option<usize> {
    std::fs::read_to_string(state_dir().join(format!("{}.signin", r.id)))
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|k| *k < r.logins.len())
}

fn keep_login(r: &Resource, k: usize) {
    let _ = std::fs::create_dir_all(state_dir());
    let _ = std::fs::write(
        state_dir().join(format!("{}.signin", r.id)),
        format!("{k}\n"),
    );
}

/// Signs in with the plan's `login` request: the session's headers. Several `login` lines are
/// alternatives (Milestone 493, tentative number): the one that signed in last first, then the
/// others in order.
pub fn login(r: &Resource) -> Result<Vec<(String, String)>, String> {
    if r.logins.is_empty() || r.tokens.is_empty() {
        return Err("no login".into());
    }
    let first = chosen_login(r);
    let order = first
        .into_iter()
        .chain((0..r.logins.len()).filter(|k| Some(*k) != first));
    let mut why = Vec::new();
    for k in order {
        match login_with(r, &r.logins[k]) {
            Ok(h) => {
                if r.logins.len() > 1 && first != Some(k) {
                    keep_login(r, k);
                }
                return Ok(h);
            }
            Err((_, e)) => why.push(e),
        }
    }
    Err(why.join("; "))
}

/// Keeps a session's headers in the state folder.
fn keep_session(r: &Resource, got: &[(String, String)]) {
    let path = state_dir().join(format!("{}.session", r.id));
    let _ = std::fs::create_dir_all(state_dir());
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let text: String = got.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect();
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Milestone 493 (tentative number): the app's first user. For each `login` line in order, its
/// `firstuser` requests (without a session; a refusal is noted, and the sign-in is tried all
/// the same, because the user may be there already), then the sign-in. The first sign-in that
/// works is the session; a server that does not answer yet is waited for until `deadline`.
/// Returns the index of that `login` line, or why none worked.
fn first_user(r: &Resource, deadline: Instant) -> Result<usize, (bool, String)> {
    let mut why = Vec::new();
    for (k, q) in r.logins.iter().enumerate() {
        for (_, s) in r.firstuser.iter().filter(|(a, _)| *a == k) {
            // Milestone 496 (tentative number): a read whose kept values are there already is
            // left out (several reads of one setup token are alternatives)
            if !s.keep.is_empty() {
                let have = ops::vars();
                if s.keep.iter().all(|(n, _)| have.contains_key(n)) {
                    continue;
                }
            }
            let path = tpl(&s.path, "setup", "");
            let body = tpl(&s.body, "setup", "");
            loop {
                match steps::http_line(&r.addr, s, &steps::filled(&r.headers), &path, &body) {
                    Net::Answer(a) if a.status / 100 == 2 => {
                        if let Err(e) = ops::keep(r, s, &a.text()) {
                            why.push(format!("firstuser {} {path}: {e}", s.method));
                        }
                        break;
                    }
                    // Milestone 575 (tentative number): a first start's form that answers with
                    // a redirect (Trilium's `POST /set-password`: 302 to its sign-in page) is
                    // done; the redirect is not followed. One to an install page says so.
                    Net::Answer(a) if a.status / 100 == 3 => {
                        if let Some(i) = installer(&a) {
                            why.push(format!("firstuser {} {path}: {i}", s.method));
                        } else if !s.keep.is_empty() {
                            if let Err(e) = ops::keep(r, s, &a.text()) {
                                why.push(format!("firstuser {} {path}: {e}", s.method));
                            }
                        }
                        break;
                    }
                    Net::Answer(a) if a.status / 100 == 4 => {
                        // Milestone 503 (tentative number): a refusal that carries what the
                        // next step needs (a sign-in that answers 403 with a pending token
                        // until the user accepts the terms) keeps it all the same
                        if !s.keep.is_empty() && ops::keep(r, s, &a.text()).is_ok() {
                            break;
                        }
                        why.push(format!(
                            "firstuser {} {path} answered {}: {}",
                            s.method,
                            a.status,
                            a.text().chars().take(120).collect::<String>()
                        ));
                        break;
                    }
                    other => {
                        if Instant::now() >= deadline {
                            return Err((
                                false,
                                format!("firstuser {} {path}: {other:?}", s.method),
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(1000));
                    }
                }
            }
        }
        loop {
            match login_with(r, q) {
                Ok(h) => {
                    keep_session(r, &h);
                    keep_login(r, k);
                    return Ok(k);
                }
                Err((true, e)) => {
                    why.push(e);
                    break;
                }
                Err((false, e)) => {
                    if Instant::now() >= deadline {
                        return Err((false, e));
                    }
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
        }
    }
    Err((true, why.join("; ")))
}

/// The plan's headers with the session's: a session header takes the place of the plan's
/// header of the same name, and a session cookie joins the plan's cookies (Milestone 550,
/// tentative number). An API that signs in by basic authentication and then takes a bearer
/// token (SFTPGo's `GET /api/v2/token`) has `header Authorization: Basic ...` for its sign-in,
/// and its other requests sent both `Authorization` headers before.
pub fn with_session(plan: &[(String, String)], got: &[(String, String)]) -> Vec<(String, String)> {
    let mut h: Vec<(String, String)> = plan
        .iter()
        .filter(|(k, _)| {
            k.eq_ignore_ascii_case("cookie") || !got.iter().any(|(g, _)| g.eq_ignore_ascii_case(k))
        })
        .cloned()
        .collect();
    for (k, v) in got {
        let joined = k.eq_ignore_ascii_case("cookie").then(|| {
            h.iter_mut()
                .find(|(x, _)| x.eq_ignore_ascii_case("cookie"))
                .map(|(_, c)| *c = format!("{c}; {v}"))
        });
        if !matches!(joined, Some(Some(()))) {
            h.push((k.clone(), v.clone()));
        }
    }
    h
}

/// The headers of a request: the plan's, and the session when the plan signs in (kept in the
/// state folder, one `name<TAB>value` line per header; `fresh` signs in again).
fn session(r: &Resource, fresh: bool) -> Result<Vec<(String, String)>, String> {
    // Milestone 575 (tentative number): the plan's headers with their kept names, filled after
    // a sign-in, which may keep a new `{csrf}`
    if r.login.is_none() {
        return Ok(steps::filled(&r.headers));
    }
    let path = state_dir().join(format!("{}.session", r.id));
    if !fresh {
        if let Ok(t) = std::fs::read_to_string(&path) {
            let kept: Vec<(String, String)> = t
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            // Milestone 575 (tentative number): the session's CSRF token is a line of its own
            if kept.len() >= r.tokens.len() && !kept.is_empty() {
                let (kept, tok) = steps::split_session(&kept);
                return Ok(with_session(
                    &steps::filled_with(&r.headers, tok.as_deref()),
                    &kept,
                ));
            }
        }
    }
    let got = login(r)?;
    keep_session(r, &got);
    let (got, tok) = steps::split_session(&got);
    Ok(with_session(
        &steps::filled_with(&r.headers, tok.as_deref()),
        &got,
    ))
}

/// A request with the session; a 401 signs in again and sends it once more (a 401 had no
/// effect). A failed sign-in is a request that never left.
fn send(
    r: &Resource,
    method: &str,
    path: &str,
    extra: &[(String, String)],
    body: &[u8],
) -> Net<Answer> {
    for fresh in [false, true] {
        let mut h = match session(r, fresh) {
            Ok(h) => h,
            Err(e) => return Net::Fail(e),
        };
        if extra
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            h.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
        }
        h.extend(extra.iter().cloned());
        // Milestone 575 (tentative number): the session's CSRF token in the body
        let filled_body;
        let body = match steps::session_token(r) {
            Some(t) if !r.csrf.is_empty() && body.windows(6).any(|w| w == b"{csrf}") => {
                let form = h.iter().any(|(k, v)| {
                    k.eq_ignore_ascii_case("content-type") && v.contains("x-www-form-urlencoded")
                });
                filled_body = steps::with_token(body, &t, form);
                &filled_body[..]
            }
            _ => body,
        };
        match net::http_bytes(&r.addr, method, path, &h, body) {
            Net::Answer(a) if a.status == 401 && r.login.is_some() && !fresh => continue,
            other => return other,
        }
    }
    unreachable!()
}

/// A template with the item, its system id and the kept names put in.
pub fn tpl(t: &str, item: &str, sid: &str) -> String {
    plan::fill_vars(&plan::fill(t, item, sid), &ops::vars())
}

/// A write's body and its extra headers: a multipart form, or the plan's text.
fn body_of(r: &Resource, item: &str) -> (Vec<u8>, Vec<(String, String)>) {
    let w = r.write.as_ref().expect("checked by the parser");
    let Some(parts) = plan::multipart_parts(&w.body) else {
        return (tpl(&w.body, item, "").into_bytes(), w.headers(&[]));
    };
    let b = format!("hydodrive{:016x}", bits::seed_of(item));
    let mut o = Vec::new();
    for (k, v, file) in parts {
        let v = tpl(&v, item, "");
        if file {
            o.extend_from_slice(
                format!(
                    "--{b}\r\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{v}\"\r\nContent-Type: {}\r\n\r\n",
                    bits::content_type(&v)
                )
                .as_bytes(),
            );
            o.extend_from_slice(&bits::file_bytes(item, &v));
            o.extend_from_slice(b"\r\n");
        } else {
            o.extend_from_slice(
                format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                    .as_bytes(),
            );
        }
    }
    o.extend_from_slice(format!("--{b}--\r\n").as_bytes());
    (
        o,
        vec![(
            "Content-Type".into(),
            format!("multipart/form-data; boundary={b}"),
        )],
    )
}

/// The bytes of the item's uploaded file (the write's first `name=@file` part), for
/// `expect file`.
pub fn file_of(r: &Resource, item: &str) -> Option<Vec<u8>> {
    let w = r.write.as_ref()?;
    let (_, name, _) = plan::multipart_parts(&w.body)?.into_iter().find(|p| p.2)?;
    Some(bits::file_bytes(item, &plan::fill(&name, item, "")))
}

/// Milestone 523 (tentative number): a refusal that an answer of `2xx` carries in its JSON
/// body, as some APIs answer every request with 200: `"success": false` (Wallos), `"ok":
/// false`, `"status": "error"` (Snipe-IT's REST API), a JSON-RPC answer's `error` (Leantime),
/// and GraphQL's `errors` without `data`. The words that name it, else None.
pub fn body_refusal(text: &str) -> Option<String> {
    use json::Value;
    let Some(Value::Obj(top)) = json::parse(text.trim()) else {
        return None;
    };
    let get = |k: &str| top.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let present = |v: Option<&Value>| match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Str(s)) => !s.is_empty(),
        Some(Value::Arr(a)) => !a.is_empty(),
        Some(Value::Obj(o)) => !o.is_empty(),
        Some(_) => true,
    };
    for k in ["success", "ok"] {
        if get(k) == Some(&Value::Bool(false)) {
            return Some(format!("\"{k}\": false"));
        }
    }
    if let Some(Value::Str(st)) = get("status") {
        if matches!(
            st.to_ascii_lowercase().as_str(),
            "error" | "fail" | "failed" | "failure"
        ) {
            return Some(format!("\"status\": \"{st}\""));
        }
    }
    if get("jsonrpc").is_some() && present(get("error")) {
        return Some("a JSON-RPC error".into());
    }
    if present(get("errors")) && !present(get("data")) {
        return Some("\"errors\" without \"data\"".into());
    }
    None
}

/// Milestone 523 (tentative number): an answer that sends the client to the app's install or
/// setup page (Apache Answer's API answers `302` to `/install` until it is installed, Leantime
/// to `/install`, Snipe-IT and DocuSeal to `/setup`): the words that say so, else None.
pub fn installer(a: &net::Answer) -> Option<String> {
    if a.status / 100 != 3 {
        return None;
    }
    let loc = a.header("location")?;
    let path = loc
        .split("://")
        .nth(1)
        .map(|r| r.find('/').map_or("/", |i| &r[i..]))
        .unwrap_or(loc);
    let low = path
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let page = low
        .split('/')
        .any(|w| w.starts_with("install") || w == "setup" || w == "wizard" || w == "onboarding");
    page.then(|| {
        format!(
            "the app answers {} with its install page ({path}): it needs its install step before \
             its API answers. Do that step in a first_ command that runs before first_drive_init (a \
             setting of the image, a command of its own, or its install form; hydo guide manifest \
             \"An app with an install step\")",
            a.status
        )
    })
}

/// Milestone 523 (tentative number): after a write that answered with a redirect elsewhere,
/// the app's top page: an app that is not installed yet may send an API request to an error page
/// (Apache Answer's install server sends every unknown route to `/50x`) and its top page to the
/// install page (`/install`).
fn root_installer(r: &Resource, a: &net::Answer) -> Option<String> {
    if a.status / 100 != 3 {
        return None;
    }
    match net::http(&r.addr, "GET", "/", &r.headers, "") {
        Net::Answer(top) => installer(&top).map(|i| {
            format!(
                "{} to {}, and {}",
                a.status,
                a.header("location").unwrap_or("?"),
                i.replacen("the app answers", "its top page answers", 1)
            )
        }),
        _ => None,
    }
}

fn http_write(r: &Resource, item: &str) -> Outcome {
    let w = r.write.as_ref().expect("checked by the parser");
    let path = tpl(&w.path, item, "");
    let (body, mut extra) = body_of(r, item);
    // Milestone 566 (tentative number): the item's id as its idempotency key
    extra.extend(retry::key_header(r, item));
    match send(r, &w.method, &path, &extra, &body) {
        Net::Fail(e) => Outcome::Fail(e),
        Net::Unknown(e) => Outcome::Unknown(e),
        Net::Answer(a) if a.status / 100 == 2 && body_refusal(&a.text()).is_some() => {
            Outcome::Fail(format!(
                "{} {path}: {} with a refusal in its body ({}): {}",
                w.method,
                a.status,
                body_refusal(&a.text()).unwrap_or_default(),
                a.text().chars().take(120).collect::<String>()
            ))
        }
        Net::Answer(a) if a.status / 100 == 2 => match &r.sid {
            Sid::Client => Outcome::Ack(item.into()),
            // Milestone 496 (tentative number): the answer's own field at its path first, then
            // the first field of that name: Metabase's new dashboard names its creator
            // (`"creator":{"id":1}`) before its own `id`
            Sid::Json(f) => match ops::field(&a.text(), f) {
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
        // Milestone 566 (tentative number): an answer that says "later" (408, 425, 429, a 409
        // without "already") leaves the outcome unknown for a resource that retries
        Net::Answer(a) if retry::later_at_first(r, item, &a) => Outcome::Unknown(format!(
            "{} {path}: {} {}",
            w.method,
            a.status,
            a.text().chars().take(120).collect::<String>()
        )),
        // the server refused the request before it took effect
        Net::Answer(a) if a.status / 100 == 4 => Outcome::Fail(format!(
            "{} {path}: {} {}",
            w.method,
            a.status,
            a.text().chars().take(120).collect::<String>()
        )),
        Net::Answer(a) => match installer(&a).or_else(|| root_installer(r, &a)) {
            // the redirect is no effect of the write: the app is not installed yet
            Some(i) => Outcome::Fail(format!("{} {path}: {i}", w.method)),
            None => Outcome::Unknown(format!("{} {path}: {}", w.method, a.status)),
        },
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
        Kind::Http => http_read(r, addr, item, sid),
        Kind::Nats => {
            let (stream, _) = stream_of(r);
            let q = format!("{{\"last_by_subj\":\"{}\"}}", nats::subject(&stream, item));
            match nats::request(
                addr,
                &format!("$JS.API.STREAM.MSG.GET.{stream}"),
                q.as_bytes(),
            ) {
                Net::Answer(m) => {
                    let t = String::from_utf8_lossy(&m.data).to_string();
                    if nats::api_error(&t).is_some() {
                        if net::json_path(&t, "error.code").as_deref() == Some("404") {
                            Found::No(format!("no message: {t}"))
                        } else {
                            Found::NoAnswer(t)
                        }
                    } else {
                        match nats::message_data(&t) {
                            Some(d) if d == v.as_bytes() => Found::Yes,
                            Some(d) => Found::No(format!(
                                "another value: {}",
                                String::from_utf8_lossy(&d)
                                    .chars()
                                    .take(40)
                                    .collect::<String>()
                            )),
                            None => Found::NoAnswer(format!("an answer without data: {t}")),
                        }
                    }
                }
                Net::Fail(e) | Net::Unknown(e) => Found::NoAnswer(e),
            }
        }
        Kind::S3 => {
            let (bucket, keys) = s3_of(r);
            let path = s3::key_path(&bucket, item);
            match s3::request(addr, "GET", &path, b"", &keys, &r.region) {
                Net::Answer(a) if a.status / 100 == 2 => {
                    if a.body == bits::file_bytes(item, "x.txt") {
                        Found::Yes
                    } else {
                        Found::No(format!("GET {path}: other bytes ({} bytes)", a.body.len()))
                    }
                }
                Net::Answer(a) if a.status == 404 => Found::No(format!("GET {path}: 404")),
                Net::Answer(a) => Found::NoAnswer(format!("GET {path}: {}", a.status)),
                Net::Fail(e) | Net::Unknown(e) => Found::NoAnswer(e),
            }
        }
        Kind::Kafka => kafka_read(r, addr, item, sid),
    }
}

/// Milestone 545 (tentative number): the path that a redirect's `Location` leads to on the
/// server at `addr`: a path, or an address of this server (its own address, or `localhost`,
/// `127.0.0.1` with its port); `None` for another server or `https`.
pub fn same_server(addr: &str, loc: &str) -> Option<String> {
    if loc.starts_with('/') && !loc.starts_with("//") {
        return Some(loc.to_string());
    }
    let rest = loc.strip_prefix("http://")?;
    let (auth, path) = match rest.find(['/', '?']) {
        Some(i) if rest[i..].starts_with('/') => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let port = |a: &str| match a.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.to_string()),
        None => (a.to_string(), "80".to_string()),
    };
    let (h, p) = port(auth);
    let (ah, ap) = port(addr);
    let local = |h: &str| matches!(h, "localhost" | "127.0.0.1" | "[::1]");
    (p == ap && (h == ah || (local(&h) && local(&ah)) || (local(&h) && ah == "0.0.0.0")))
        .then_some(path)
}

/// Whether a redirect's path is a sign-in page (`/login`, `/auth/signin`, `/users/sign_in`).
pub fn signin_path(path: &str) -> bool {
    let p = path.split('?').next().unwrap_or(path).to_ascii_lowercase();
    ["login", "signin", "sign_in", "sign-in", "/auth"]
        .iter()
        .any(|w| p.contains(w))
}

/// How many redirects on the same server a read follows.
const REDIRECTS: usize = 5;

fn http_read(r: &Resource, addr: &str, item: &str, sid: &str) -> Found {
    let mut taken = String::new();
    let n = r.reads.len();
    for (k, st) in r.reads.iter().enumerate() {
        let path = tpl(&st.path, item, sid).replace("{ref}", &taken);
        // Milestone 493 (tentative number): a read by another method, with its body
        let body = tpl(&st.body, item, sid).replace("{ref}", &taken);
        let m = st.method.as_str();
        let mut h = match session(r, false) {
            Ok(h) => h,
            Err(e) => return Found::NoAnswer(e),
        };
        let mut a = net::http_whole_or_short(addr, m, &path, &h, &body);
        let mut fresh = false;
        if matches!(&a, Net::Answer(x) if x.status == 401) && r.login.is_some() {
            fresh = true;
            match session(r, true) {
                Ok(nh) => {
                    h = nh;
                    a = net::http_whole_or_short(addr, m, &path, &h, &body)
                }
                Err(e) => return Found::NoAnswer(e),
            }
        }
        // Milestone 545 (tentative number): a redirect on the same server is followed (a
        // missing item's page that redirects to a not-found page); a redirect to another server
        // is named, and judged by its `Location` when the plan expects a text (a link
        // shortener's link, whose target holds the written value)
        let mut shown = format!("{m} {path}");
        let (mut fm, mut fb) = (m.to_string(), body.clone());
        for _ in 0..REDIRECTS {
            let Net::Answer(x) = &a else { break };
            if !matches!(x.status, 301 | 302 | 303 | 307 | 308) {
                break;
            }
            let Some(loc) = x.header("location").map(str::to_string) else {
                break;
            };
            let Some(next) = same_server(addr, &loc) else {
                let want = tpl(&r.expect, item, sid);
                if k + 1 == n && r.expect != "file" && !want.is_empty() {
                    return if loc.contains(&want) {
                        Found::Yes
                    } else {
                        Found::No(format!(
                            "{shown} answered {} to {loc}, without {want}",
                            x.status
                        ))
                    };
                }
                return Found::NoAnswer(format!(
                    "{shown} answered {} to {loc}, another server, which a read does not follow",
                    x.status
                ));
            };
            // a sign-in page is no answer about the item: sign in again once, else name it
            if signin_path(&next) {
                if r.login.is_some() && !fresh {
                    fresh = true;
                    match session(r, true) {
                        Ok(nh) => {
                            h = nh;
                            (fm, fb) = (m.to_string(), body.clone());
                            shown = format!("{m} {path}");
                            a = net::http_whole_or_short(addr, m, &path, &h, &body);
                            continue;
                        }
                        Err(e) => return Found::NoAnswer(e),
                    }
                }
                return Found::NoAnswer(format!(
                    "{shown} answered {} to {loc}, a sign-in page",
                    x.status
                ));
            }
            if x.status == 303 || (fm != "GET" && fm != "HEAD" && x.status <= 302) {
                (fm, fb) = ("GET".to_string(), String::new());
            }
            shown = format!("{shown} (redirected to {fm} {next})");
            a = net::http_whole_or_short(addr, &fm, &next, &h, &fb);
        }
        match a {
            Net::Answer(a) if a.status / 100 == 2 => {
                if k + 1 < n {
                    if let Some(f) = &st.take {
                        match net::json_path(&a.text(), f) {
                            Some(v) => taken = v,
                            None => {
                                return Found::No(format!(
                                    "{shown} answered {} without {f}",
                                    a.status
                                ))
                            }
                        }
                    }
                    continue;
                }
                // Milestone 545 (tentative number): an answer that ended before its
                // Content-Length is the server's answer: the bytes it has (a file that a power
                // cut left empty, whose recorded length the server still announces)
                let cut = match a.short {
                    Some(l) => format!(", and the answer announced {l} bytes and ended"),
                    None => String::new(),
                };
                if r.expect == "file" {
                    let want = file_of(r, item).unwrap_or_default();
                    return if a.body == want {
                        Found::Yes
                    } else {
                        Found::No(format!(
                            "{shown}: other bytes ({} of {} bytes{cut})",
                            a.body.len(),
                            want.len()
                        ))
                    };
                }
                let want = tpl(&r.expect, item, sid);
                return if a.text().contains(&want) {
                    Found::Yes
                } else {
                    Found::No(format!("{shown} answered {} without {want}{cut}", a.status))
                };
            }
            Net::Answer(a) if a.status == 404 || a.status == 410 => {
                return Found::No(format!("{shown}: {}", a.status))
            }
            Net::Answer(a) => return Found::NoAnswer(format!("{shown}: {}", a.status)),
            Net::Fail(e) | Net::Unknown(e) => return Found::NoAnswer(e),
        }
    }
    Found::NoAnswer("the plan has no read".into())
}

/// A Kafka item: the record at its offset, or (without an acknowledged offset) anywhere in the
/// partition.
fn kafka_read(r: &Resource, addr: &str, item: &str, sid: &str) -> Found {
    let (topic, _) = stream_of(r);
    let v = plan::value_of(item);
    let judge = |rec: &kafka::Rec| {
        if rec.2 == v.as_bytes() {
            Found::Yes
        } else {
            Found::No(format!("the record of {item} holds another value"))
        }
    };
    if let Ok(off) = sid.parse::<i64>() {
        return match kafka::fetch(addr, &topic, off) {
            Net::Answer((recs, hw)) => match recs.iter().find(|x| x.0 == off) {
                Some(rec) if rec.1 == item.as_bytes() => judge(rec),
                Some(rec) => Found::No(format!(
                    "offset {off} holds another record ({})",
                    String::from_utf8_lossy(&rec.1)
                )),
                None if hw <= off => {
                    Found::No(format!("the partition ends at offset {hw}, before {off}"))
                }
                None => Found::No(format!("no record at offset {off} (high watermark {hw})")),
            },
            Net::Fail(e) | Net::Unknown(e) => Found::NoAnswer(e),
        };
    }
    let mut at = 0i64;
    for _ in 0..100_000 {
        match kafka::fetch(addr, &topic, at) {
            Net::Answer((recs, hw)) => {
                if let Some(rec) = recs.iter().find(|x| x.1 == item.as_bytes()) {
                    return judge(rec);
                }
                match recs.last() {
                    Some(last) if last.0 + 1 < hw => at = last.0 + 1,
                    _ => return Found::No(format!("not in the partition (high watermark {hw})")),
                }
            }
            Net::Fail(e) | Net::Unknown(e) => return Found::NoAnswer(e),
        }
    }
    Found::NoAnswer("the partition is too long to scan".into())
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
        // Milestone 429: kept names (`@<name>~<value> var`) and jobs (`^<item>~<job id> job`);
        // Milestone 571 (tentative number): the objects of `api` (`&<object>~<id> api`)
        if id.starts_with('@') || id.starts_with('^') || id.starts_with('&') {
            continue;
        }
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
    // Milestone 566 (tentative number): a write that a resource retries is unknown until it is
    // answered, so a command that its time limit stops leaves it to the retries
    if r.retry.is_some() {
        append("HYDO_OUTCOMES", &format!("{item} unknown"));
    }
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
            // Milestone 429: a client shows the list again after a save, so a cache of the
            // list holds the newest one (not judged here: the read-back judges the list)
            if r.list.is_some() {
                ops::list_after_write(r, out);
            }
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
    // Milestone 566 (tentative number): the retries with the same key come first, as a client
    // sends them once the faults end; the writes that they acknowledge are read back too
    let tried = retry::run(p, out);
    let by = items(p);
    let deadline = Instant::now() + Duration::from_secs(p.settle_s);
    let (mut judged, mut lost, mut unread) = (0usize, 0usize, 0usize);
    let mut proc_n = 900_000u64;
    // the acknowledged items that the read-back found, for the lists and aggregates
    let mut present: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (rid, list) in &by {
        let r = p.find(rid).expect("filtered");
        // every item is read until it is found or the deadline passes
        let mut state: Vec<Found> = vec![Found::NoAnswer("not read".into()); list.len()];
        // Milestone 437 (tentative number): the resource's list, by the item's value, judges an
        // item that its read by id cannot: one whose system id this boot does not know (the
        // recovery boot after a power cut may carry one outcome per item, without the ids), and
        // one whose read the server answers with a client error, as Vaultwarden answers 400 to
        // an item that does not exist (after a power cut that lost it)
        let unknown_sid =
            |item: &str, sid: &str| sid == item && r.sid != plan::Sid::Client && r.list.is_some();
        loop {
            let mut words: Option<Result<std::collections::BTreeSet<String>, String>> = None;
            for (k, (item, _, sid)) in list.iter().enumerate() {
                if state[k] == Found::Yes {
                    continue;
                }
                let read = if unknown_sid(item, sid) {
                    None
                } else {
                    Some(read_item(r, &r.addr, item, sid))
                };
                let refused = match &read {
                    None => Some("its system id was not kept: a power cut".to_string()),
                    Some(Found::NoAnswer(m)) if r.list.is_some() && client_error(m) => Some(
                        format!("its read answered {}", m.rsplit(": ").next().unwrap_or(m)),
                    ),
                    _ => None,
                };
                state[k] = match (read, refused) {
                    (Some(f), None) => f,
                    (_, Some(why)) => {
                        let w = words.get_or_insert_with(|| ops::list_now(r).map(|(w, _)| w));
                        match w {
                            Ok(w) if ops::shows(w, item, "") => Found::Yes,
                            Ok(_) => Found::No(format!("not in the list ({why})")),
                            Err(e) => Found::NoAnswer(e.clone()),
                        }
                    }
                    (None, None) => unreachable!(),
                };
            }
            if state.iter().all(|s| *s == Found::Yes) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        // Milestone 429: a loss that the system documents for a fault that this run made is
        // not judged as a lost write: its status is `s=ok` without `f=` (the acknowledgement
        // stands, the effect is not judged), and it is the known finding
        // drive.<id>.documented_loss
        let fault = ops::documented_fault(r);
        let mut excused: Vec<String> = Vec::new();
        if fault.is_some() {
            for (k, (item, acked, _)) in list.iter().enumerate() {
                if *acked && matches!(state[k], Found::No(_)) {
                    excused.push(item.clone());
                }
            }
        }
        for (k, (item, acked, sid)) in list.iter().enumerate() {
            if *acked && state[k] == Found::Yes {
                present
                    .entry(rid.clone())
                    .or_default()
                    .push((item.clone(), sid.clone()));
            }
        }
        // Milestone 566 (tentative number): the effects of each item of a resource that retries,
        // counted (f=<count>), for the claim `effects: at-most-one`
        let mut counts: BTreeMap<String, Option<u64>> = BTreeMap::new();
        if r.retry.is_some() {
            for (k, (item, _, sid)) in list.iter().enumerate() {
                let c = match &state[k] {
                    Found::Yes => Some(retry::count(r, item, sid).unwrap_or(1).max(1)),
                    Found::No(_) => Some(0),
                    Found::NoAnswer(_) => None,
                };
                counts.insert(item.clone(), c);
            }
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
                        Found::Yes => match counts.get(item) {
                            Some(Some(n)) => format!("s=ok;f={n}"),
                            _ => "s=ok;f=1".to_string(),
                        },
                        Found::No(_) if excused.contains(item) => "s=ok".to_string(),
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
        if let (Some((what, why)), false) = (&fault, excused.is_empty()) {
            ops::documented_loss(r, what, why, &excused, out);
        }
        if let Some(t) = tried.get(rid) {
            let sids: BTreeMap<String, String> = list
                .iter()
                .map(|(i, _, s)| (i.clone(), s.clone()))
                .collect();
            retry::judge(r, t, &counts, &sids, out);
        }
    }
    // a resource whose retried items are none of the read-back's (each refused): judged too
    for (rid, t) in &tried {
        if !by.contains_key(rid) {
            if let Some(r) = p.find(rid) {
                retry::judge(r, t, &BTreeMap::new(), &BTreeMap::new(), out);
            }
        }
    }
    let total: usize = by.values().map(Vec::len).sum();
    let _ = writeln!(
        out,
        "hydo-drive: read back {judged} of {total} items: {lost} acknowledged items missing, {unread} without an answer"
    );
    // Milestone 429: the lists, their counts and the aggregates, at the end
    for r in &p.resources {
        let empty = Vec::new();
        ops::judge_end(p, r, present.get(&r.id).unwrap_or(&empty), out);
    }
    0
}

/// Whether a read's failure (`GET <path>: <status>`) is a client error that says the item is
/// not there or not valid: a 4xx other than 401, 403, 408 and 429.
pub fn client_error(m: &str) -> bool {
    m.rsplit(": ")
        .next()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .is_some_and(|s| (400..500).contains(&s) && ![401, 403, 408, 429].contains(&s))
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

fn probe(r: &Resource, tag: &str) -> Result<String, String> {
    let item = plan::item_id(&r.id, tag);
    match write_item(r, &item) {
        Outcome::Ack(sid) => {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match read_item(r, &r.addr, &item, &sid) {
                    Found::Yes => return Ok(sid),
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

/// Milestone 521: the setup requests whose kept names no file has, sent once more and their names
/// kept. That is the recovery boot after a power cut that came before the workload's first
/// command, which writes the kept names into `$HYDO_OUTCOMES` ([`ops::carry_vars`]): the state
/// folder is gone with `/tmp`, and without `test.first_records` the run's `$HYDO_OUTCOMES` had no
/// such line. No item was acknowledged before that command, so no read-back needs the old value;
/// a write of the check takes a new one. A request that fails leaves the name empty, as before.
fn remake_vars(r: &Resource) {
    let have = ops::vars();
    for s in &r.setup {
        if s.keep.is_empty() || s.keep.iter().all(|(n, _)| have.contains_key(n)) {
            continue;
        }
        let path = tpl(&s.path, "setup", "");
        let body = tpl(&s.body, "setup", "");
        let answer = if s.signed {
            match session(r, false) {
                Ok(h) => steps::http_line(&r.addr, s, &h, &path, &body),
                Err(e) => Net::Fail(e),
            }
        } else {
            steps::http_line(&r.addr, s, &steps::filled(&r.headers), &path, &body)
        };
        if let Net::Answer(a) = answer {
            if a.status / 100 == 2 {
                let _ = ops::keep(r, s, &a.text());
            }
        }
    }
}

fn cmd_serves(p: &Plan, out: &mut dyn Write) -> i32 {
    let tag = format!("probe{}", now_ns().replace('-', "0"));
    for r in &p.resources {
        remake_vars(r);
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
        if let Err(e) = create(r, deadline) {
            let line = format!("plan: resource {} ({}): {e}", r.id, r.addr);
            say(&line);
            let _ = writeln!(out, "hydo-drive: {line}");
            return 3;
        }
        if !r.firstuser.is_empty() || r.logins.len() > 1 {
            match first_user(r, deadline) {
                Ok(k) => {
                    let q = &r.logins[k];
                    let _ = writeln!(
                        out,
                        "hydo-drive: {} signs in with login line {} of {} ({} {})",
                        r.id,
                        k + 1,
                        r.logins.len(),
                        q.method,
                        q.path
                    );
                }
                Err((answered, e)) => {
                    let line = format!(
                        "plan: resource {} ({}): no sign-in worked: {e}; fix the `firstuser` or `login` lines of hydo/workload/helper_drive.conf",
                        r.id, r.addr
                    );
                    say(&line);
                    let _ = writeln!(out, "hydo-drive: {line}");
                    return if answered { 3 } else { 2 };
                }
            }
        }
        for s in &r.setup {
            loop {
                let path = tpl(&s.path, "setup", "");
                let body = tpl(&s.body, "setup", "");
                let answer = if s.signed {
                    match session(r, false) {
                        Ok(h) => steps::http_line(&r.addr, s, &h, &path, &body),
                        Err(e) => Net::Fail(e),
                    }
                } else {
                    steps::http_line(&r.addr, s, &steps::filled(&r.headers), &path, &body)
                };
                match answer {
                    Net::Answer(a)
                        if a.status / 100 == 2 && body_refusal(&a.text()).is_some()
                            || installer(&a).is_some() =>
                    {
                        let why = match installer(&a) {
                            Some(i) => format!(": {i}"),
                            None => format!(
                                " answered {} with a refusal in its body: {}; fix its `setup` line in hydo/workload/helper_drive.conf",
                                a.status,
                                a.text().chars().take(160).collect::<String>()
                            ),
                        };
                        let line =
                            format!("plan: resource {}: setup {} {path}{why}", r.id, s.method);
                        say(&line);
                        let _ = writeln!(out, "hydo-drive: {line}");
                        return 3;
                    }
                    Net::Answer(a)
                        if a.status / 100 == 2 || (a.status == 409 && s.keep.is_empty()) =>
                    {
                        if let Err(e) = ops::keep(r, s, &a.text()) {
                            let line = format!(
                                "plan: resource {}: setup {} {path}: {e}; fix its `keep` line in hydo/workload/helper_drive.conf",
                                r.id, s.method
                            );
                            say(&line);
                            let _ = writeln!(out, "hydo-drive: {line}");
                            return 3;
                        }
                        break;
                    }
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
        let trial_sid = loop {
            match probe(r, "trial") {
                Ok(sid) => break sid,
                Err(e) => {
                    // a server that does not answer yet is waited for; an answer that refuses
                    // the plan is the plan's mistake, said in one line
                    let refused = r.kind == Kind::Http
                        && (e.starts_with("the write failed: ") && e.contains(" /")
                            || e.starts_with("the read does not show"));
                    if refused || Instant::now() >= deadline {
                        let what = if r.guess { "the guessed " } else { "" };
                        // Milestone 523 (tentative number): an app that is not installed yet
                        // needs its install step, not another plan line
                        let line = if e.contains("with its install page") {
                            format!("plan: resource {} ({}): {e}", r.id, r.addr)
                        } else {
                            format!(
                                "plan: resource {} ({}): {e}; {what}`write`, `sid` or `read` line of hydo/workload/helper_drive.conf needs a person",
                                r.id, r.addr
                            )
                        };
                        say(&line);
                        let _ = writeln!(out, "hydo-drive: {line}");
                        return 3;
                    }
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
        };
        // Milestone 566 (tentative number): the `effects` read counts the trial write
        if r.effects.is_some() {
            let item = plan::item_id(&r.id, "trial");
            match retry::count(r, &item, &trial_sid) {
                Some(n) if n >= 1 => {}
                got => {
                    let line = format!(
                        "plan: resource {} ({}): the `effects` read counts {} effects of the trial write {item}; fix the `effects` line of hydo/workload/helper_drive.conf",
                        r.id,
                        r.addr,
                        got.map(|n| n.to_string()).unwrap_or_else(|| "no".into())
                    );
                    say(&line);
                    let _ = writeln!(out, "hydo-drive: {line}");
                    return 3;
                }
            }
        }
        if let Err(e) = ops::init_ops(r, deadline) {
            let line = format!("plan: resource {} ({}): {e}", r.id, r.addr);
            say(&line);
            let _ = writeln!(out, "hydo-drive: {line}");
            return 3;
        }
        let _ = writeln!(out, "hydo-drive: {} takes a write and shows it", r.id);
    }
    0
}

/// The stream, topic or bucket of a NATS, Kafka or S3 resource, made by `init` (an existing one
/// is fine), tried again until the deadline while the server does not answer.
fn create(r: &Resource, deadline: Instant) -> Result<(), String> {
    loop {
        let res = match r.kind {
            Kind::Redis | Kind::Http => return Ok(()),
            Kind::Nats => {
                let (name, copies) = stream_of(r);
                match nats::request(
                    &r.addr,
                    &format!("$JS.API.STREAM.CREATE.{name}"),
                    nats::create_body(&name, copies).as_bytes(),
                ) {
                    Net::Answer(m) => {
                        let t = String::from_utf8_lossy(&m.data).to_string();
                        match nats::api_error(&t) {
                            // 10058: the stream exists
                            None => Ok(()),
                            Some(c) if c == "10058" => Ok(()),
                            Some(_) => Err(format!("the stream's creation answered {t}")),
                        }
                    }
                    Net::Fail(e) | Net::Unknown(e) => Err(e),
                }
            }
            Kind::Kafka => {
                let (name, copies) = stream_of(r);
                kafka::create_topic(&r.addr, &name, copies)
            }
            Kind::S3 => {
                let (bucket, keys) = s3_of(r);
                match s3::request(&r.addr, "PUT", &format!("/{bucket}"), b"", &keys, &r.region) {
                    Net::Answer(a) if a.status / 100 == 2 || a.status == 409 => Ok(()),
                    Net::Answer(a) if a.status == 403 => {
                        return Err(format!(
                            "PUT /{bucket} answered 403: {}; fix the `keys` line of hydo/workload/helper_drive.conf",
                            a.text().chars().take(160).collect::<String>()
                        ))
                    }
                    Net::Answer(a) => Err(format!("PUT /{bucket}: {}", a.status)),
                    Net::Fail(e) | Net::Unknown(e) => Err(e),
                }
            }
        };
        match res {
            Ok(()) => return Ok(()),
            Err(e) if Instant::now() >= deadline => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(1000)),
        }
    }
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
        "nats" => i32::from(!nats::ping(addr)),
        "kafka" => match kafka::metadata(addr, "") {
            Net::Answer(_) => 0,
            _ => 1,
        },
        // with a path, a 2xx answer of it; without, any answer of `/`
        "http" | "s3" => match args.get(2) {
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
    // Milestone 521: the workload's commands carry the kept names into $HYDO_OUTCOMES
    if matches!(first, "write" | "list" | "patch" | "job" | "api") {
        ops::carry_vars();
    }
    match first {
        "write" => cmd_write(&p, &args[1..], out),
        "readback" => cmd_readback(&p, out),
        "replicas" => cmd_replicas(&p, out),
        "serves" => cmd_serves(&p, out),
        "init" => cmd_init(&p, &args[1..], out),
        "list" => ops::cmd_list(&p, out),
        "patch" => ops::cmd_patch(&p, out),
        "job" => ops::cmd_job(&p, out),
        "jobs" => ops::cmd_jobs(&p, out),
        // Milestone 571 (tentative number): the consistency workload of the API
        "api" => api::cmd_api(&p, &args[1..], out),
        "api-final" => api::cmd_api_final(&p, &args[1..], out),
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
