//! Workloads from an app's recorded traffic (Milestone 573, tentative number;
//! docs/design/traffic-workloads.md): `hydo onboard --from-har FILE` and `--from-postman FILE`
//! turn a recorded session (a browser's HAR export, or a Postman collection) into resources of
//! hydo-drive's plan (`hydo/workload/helper_drive.conf`), in the plan's existing language.
//!
//! The steps:
//! 1. read the recording into [`Step`]s, and leave out what is no request of the app: static
//!    files, other origins, `OPTIONS` and `HEAD`, failed requests, streams;
//! 2. link the steps: a value that an answer gave (an id, a token, a `Location`) and a later
//!    request sends becomes a variable `{name}` of that request (a Postman collection names its
//!    variables itself, in its test scripts);
//! 3. find the sign-in: the request that sends a password or basic authentication and whose
//!    answer gives the token or the cookie that later requests send. Its recorded token and
//!    cookie are left out, and hydo-drive signs in again the way the recording did. A request
//!    before it that sends the same password made the account (`firstuser`);
//! 4. make one resource per kind of write (a `POST` or `PUT` route) that a later read shows: the
//!    requests whose answers the write needs become `setup` lines with `keep`, the recorded
//!    text that the read showed becomes the item's own value `{v}`, and the read becomes the
//!    `read` line;
//! 5. the pages that the recording read without a sign-in become a check: each answers `2xx`
//!    again after the faults end (`checks/eventually_traffic_pages`).

use crate::autogen::Svc;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// A request body.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    None,
    Json(Value),
    Form(Vec<(String, String)>),
    Multipart(Vec<Part>),
    Raw(String),
}

/// A field of a multipart form: a file when `file` names one.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub value: String,
    pub file: Option<String>,
}

/// One request of the recording, with its answer.
#[derive(Debug, Clone)]
pub struct Step {
    pub method: String,
    /// `host:port` as recorded ("" when the recording does not say).
    pub origin: String,
    /// The path and the query; `{name}` marks a variable after [`link`].
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    /// The request's content type.
    pub mime: String,
    pub status: Option<u16>,
    /// The answer's text, when the recording holds it.
    pub resp: Option<String>,
    pub resp_headers: Vec<(String, String)>,
    /// The variables that this answer gives: (name, JSON path of hydo-drive, or `@location`).
    pub produces: Vec<(String, String)>,
    /// The request sent a cookie or an `Authorization` header.
    pub signed: bool,
    /// A static file, a stream, a preflight: no request of the app's API.
    pub skip: bool,
}

impl Step {
    fn new(method: &str, origin: &str, path: &str) -> Step {
        Step {
            method: method.to_ascii_uppercase(),
            origin: origin.to_string(),
            path: path.to_string(),
            headers: Vec::new(),
            body: Body::None,
            mime: String::new(),
            status: None,
            resp: None,
            resp_headers: Vec::new(),
            produces: Vec::new(),
            signed: false,
            skip: false,
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn resp_header_all(&self, name: &str) -> Vec<&str> {
        self.resp_headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }

    fn ok(&self) -> bool {
        self.status.is_none_or(|s| (200..400).contains(&s))
    }

    fn route(&self) -> &str {
        self.path.split('?').next().unwrap_or(&self.path)
    }
}

// ------------------------------------------------------------------------------- reading

/// `scheme://host:port/path?query` as (`host:port`, `/path?query`); the port of the scheme when
/// the URL names none.
pub fn split_url(url: &str) -> (String, String) {
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => return (String::new(), url.to_string()),
    };
    let (auth, path) = match rest.find(['/', '?']) {
        Some(i) if rest[i..].starts_with('/') => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let auth = auth.rsplit('@').next().unwrap_or(auth).to_ascii_lowercase();
    let has_port = auth
        .rsplit_once(':')
        .is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()));
    let origin = if has_port {
        auth
    } else {
        format!("{auth}:{}", if scheme == "https" { 443 } else { 80 })
    };
    (origin, path.split('#').next().unwrap_or(&path).to_string())
}

const STATIC_EXT: &[&str] = &[
    "js",
    "mjs",
    "cjs",
    "css",
    "map",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "svg",
    "ico",
    "woff",
    "woff2",
    "ttf",
    "otf",
    "eot",
    "webp",
    "avif",
    "webmanifest",
    "mp4",
    "webm",
    "mp3",
    "wasm",
];

fn static_path(path: &str) -> bool {
    let route = path.split('?').next().unwrap_or(path);
    let last = route.rsplit('/').next().unwrap_or("");
    last.rsplit_once('.')
        .is_some_and(|(_, e)| STATIC_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

fn static_mime(m: &str) -> bool {
    let m = m.to_ascii_lowercase();
    m.starts_with("image/")
        || m.starts_with("font/")
        || m.starts_with("video/")
        || m.starts_with("audio/")
        || m.contains("css")
        || m.contains("javascript")
        || m.contains("event-stream")
}

/// The bytes of standard base64 (padding optional), or None.
fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// A percent-encoded text, decoded (`+` is a space, as a form writes it).
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 3 <= b.len())
            .then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok())
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (hex, b[i]) {
            (Some(x), _) => {
                out.push(x);
                i += 3;
                continue;
            }
            (None, b'+') => out.push(b' '),
            (None, c) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~{}".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn form_pairs(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (pct_decode(k), pct_decode(v)),
            None => (pct_decode(p), String::new()),
        })
        .collect()
}

/// The fields of a multipart body, by the boundary of its content type.
fn multipart_of(mime: &str, text: &str) -> Vec<Part> {
    let Some(b) = mime
        .split(';')
        .find_map(|x| x.trim().strip_prefix("boundary="))
        .map(|b| b.trim_matches('"').to_string())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for chunk in text.split(&format!("--{b}")) {
        let chunk = chunk.trim_start_matches("\r\n").trim_start_matches('\n');
        let Some((head, value)) = chunk
            .split_once("\r\n\r\n")
            .or_else(|| chunk.split_once("\n\n"))
        else {
            continue;
        };
        let disp = head
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-disposition"))
            .unwrap_or("");
        let attr = |n: &str| {
            disp.split(';')
                .find_map(|x| x.trim().strip_prefix(&format!("{n}=")))
                .map(|v| v.trim_matches('"').to_string())
        };
        let Some(name) = attr("name") else { continue };
        let value = value
            .strip_suffix("\r\n")
            .or_else(|| value.strip_suffix('\n'))
            .unwrap_or(value);
        out.push(Part {
            name,
            value: value.to_string(),
            file: attr("filename"),
        });
    }
    out
}

fn body_of(mime: &str, text: &str) -> Body {
    let m = mime.to_ascii_lowercase();
    if text.trim().is_empty() {
        return Body::None;
    }
    // `curl -d text` labels any text a form: a form has `name=value` pairs
    if m.contains("x-www-form-urlencoded") && text.contains('=') {
        return Body::Form(form_pairs(text));
    }
    if m.contains("multipart/form-data") {
        return Body::Multipart(multipart_of(mime, text));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v) if v.is_object() || v.is_array() => Body::Json(v),
        _ => Body::Raw(text.to_string()),
    }
}

/// The requests of a HAR file (HTTP Archive 1.2, what a browser's developer tools export).
pub fn from_har(text: &str) -> Result<Vec<Step>, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("not a HAR file (not JSON: {e})"))?;
    let entries = v["log"]["entries"]
        .as_array()
        .ok_or("not a HAR file: it has no log.entries")?;
    let mut out = Vec::new();
    for e in entries {
        let rq = &e["request"];
        let rs = &e["response"];
        let Some(url) = rq["url"].as_str() else {
            continue;
        };
        let (origin, path) = split_url(url);
        let mut st = Step::new(rq["method"].as_str().unwrap_or("GET"), &origin, &path);
        let pairs = |h: &Value| -> Vec<(String, String)> {
            h.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            let k = x["name"].as_str()?;
                            (!k.starts_with(':'))
                                .then(|| (k.to_string(), x["value"].as_str().unwrap_or("").into()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        st.headers = pairs(&rq["headers"]);
        st.resp_headers = pairs(&rs["headers"]);
        // a HAR file may list the cookies apart from the headers
        if st.header("cookie").is_none() {
            let c: Vec<String> = rq["cookies"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            Some(format!(
                                "{}={}",
                                x["name"].as_str()?,
                                x["value"].as_str().unwrap_or("")
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !c.is_empty() {
                st.headers.push(("Cookie".into(), c.join("; ")));
            }
        }
        if st.resp_header_all("set-cookie").is_empty() {
            for x in rs["cookies"].as_array().into_iter().flatten() {
                if let Some(n) = x["name"].as_str() {
                    st.resp_headers.push((
                        "Set-Cookie".into(),
                        format!("{n}={}", x["value"].as_str().unwrap_or("")),
                    ));
                }
            }
        }
        st.signed = st.header("cookie").is_some() || st.header("authorization").is_some();
        let pd = &rq["postData"];
        st.mime = pd["mimeType"]
            .as_str()
            .map(str::to_string)
            .or_else(|| st.header("content-type").map(str::to_string))
            .unwrap_or_default();
        let text = pd["text"].as_str().unwrap_or("");
        st.body = if text.is_empty() {
            match pd["params"].as_array() {
                Some(ps) if !ps.is_empty() => {
                    let parts: Vec<Part> = ps
                        .iter()
                        .map(|p| Part {
                            name: p["name"].as_str().unwrap_or("").into(),
                            value: p["value"].as_str().unwrap_or("").into(),
                            file: p["fileName"].as_str().map(str::to_string),
                        })
                        .collect();
                    if st.mime.to_ascii_lowercase().contains("multipart") {
                        Body::Multipart(parts)
                    } else {
                        Body::Form(parts.into_iter().map(|p| (p.name, p.value)).collect())
                    }
                }
                _ => Body::None,
            }
        } else {
            body_of(&st.mime, text)
        };
        st.status = rs["status"].as_u64().map(|s| s as u16);
        let c = &rs["content"];
        st.resp = c["text"].as_str().and_then(|t| {
            if c["encoding"].as_str() == Some("base64") {
                unbase64(t).and_then(|b| String::from_utf8(b).ok())
            } else {
                Some(t.to_string())
            }
        });
        let kind = e["_resourceType"].as_str().unwrap_or("");
        let resp_mime = c["mimeType"].as_str().unwrap_or("");
        st.skip = matches!(
            kind,
            "stylesheet" | "script" | "image" | "font" | "media" | "manifest" | "websocket"
        ) || matches!(st.method.as_str(), "OPTIONS" | "HEAD" | "CONNECT")
            || st.status.is_some_and(|s| s == 0 || s == 101)
            || static_path(&st.path)
            || (st.method == "GET" && static_mime(resp_mime));
        out.push(st);
    }
    Ok(out)
}

// ------------------------------------------------------------------------------- Postman

/// The variables that a Postman test script sets from the answer: (variable, JSON path).
pub fn postman_sets(script: &str) -> Vec<(String, String)> {
    // the names of local variables that hold the answer's JSON
    let mut json_vars: Vec<String> = Vec::new();
    for l in script.lines() {
        let l = l.trim();
        if l.contains("pm.response.json()") || l.contains("JSON.parse(responseBody)") {
            if let Some((lhs, _)) = l.split_once('=') {
                let name = lhs
                    .trim()
                    .trim_start_matches("var ")
                    .trim_start_matches("let ")
                    .trim_start_matches("const ")
                    .trim();
                if !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    json_vars.push(name.to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut rest = script;
    while let Some(i) = rest.find(".set(") {
        let before = &rest[..i];
        let after = &rest[i + 5..];
        rest = after;
        let scoped = [
            "pm.environment",
            "pm.collectionVariables",
            "pm.globals",
            "pm.variables",
            "postman",
        ]
        .iter()
        .any(|s| before.ends_with(s));
        if !scoped {
            continue;
        }
        let Some(q) = after
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))
        else {
            continue;
        };
        let Some(end) = after[1..].find(q) else {
            continue;
        };
        let var = after[1..1 + end].to_string();
        let tail = after[1 + end + 1..]
            .trim_start()
            .trim_start_matches(',')
            .trim_start();
        // the second argument: up to the `)` that closes `.set(`
        let mut depth = 0usize;
        let mut expr = String::new();
        for c in tail.chars() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' if depth == 0 => break,
                ')' | ']' => depth -= 1,
                ';' | '\n' if depth == 0 => break,
                _ => {}
            }
            expr.push(c);
        }
        let expr = expr.trim().to_string();
        let path = if expr.contains("headers.get") || expr.contains("getResponseHeader") {
            Some("@location".to_string())
        } else {
            let tail = expr
                .strip_prefix("pm.response.json()")
                .or_else(|| expr.strip_prefix("JSON.parse(responseBody)"))
                .map(str::to_string)
                .or_else(|| {
                    json_vars.iter().find_map(|j| {
                        expr.strip_prefix(j.as_str())
                            .filter(|t| t.is_empty() || t.starts_with(['.', '[']))
                            .map(str::to_string)
                    })
                });
            tail.map(|t| js_path(&t))
        };
        if let Some(p) = path {
            out.push((var, p));
        }
    }
    out
}

/// `.data.id`, `["data"][0].id` as hydo-drive's path `data.0.id` (`.` for the whole answer).
fn js_path(t: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_br = false;
    for c in t.chars() {
        match c {
            '.' if !in_br => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            '[' => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
                in_br = true;
            }
            ']' => {
                parts.push(
                    std::mem::take(&mut cur)
                        .trim_matches(['"', '\''])
                        .to_string(),
                );
                in_br = false;
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join(".")
    }
}

/// A variable's name as a plan's kept name: letters, digits and `_`, lowercase.
fn var_name(n: &str) -> String {
    let s: String = n
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect::<String>()
        .to_ascii_lowercase();
    if matches!(s.as_str(), "id" | "v" | "sid" | "ref" | "jid") || s.is_empty() {
        format!("{s}x")
    } else {
        s
    }
}

/// `{{name}}` of a Postman text: a collection variable's value, a dynamic variable (`{{$guid}}`)
/// as the item's value `{v}`, and a variable that a script sets as the plan's `{name}`.
fn postman_text(t: &str, vals: &[(String, String)], set: &BTreeSet<String>) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            return out;
        };
        let name = after[..j].trim();
        if name.starts_with('$') {
            out.push_str("{v}");
        } else if set.contains(name) {
            out.push_str(&format!("{{{}}}", var_name(name)));
        } else if let Some((_, v)) = vals.iter().find(|(k, _)| k == name) {
            out.push_str(&postman_text(v, vals, set));
        } else {
            out.push_str(&format!("{{{{{name}}}}}"));
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    out
}

fn postman_items<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    for it in v["item"].as_array().into_iter().flatten() {
        if it.get("item").is_some() {
            postman_items(it, out);
        } else if it.get("request").is_some() {
            out.push(it);
        }
    }
}

fn postman_auth(a: &Value) -> Option<(String, String)> {
    let kv = |list: &Value, k: &str| -> Option<String> {
        list.as_array()?
            .iter()
            .find(|x| x["key"].as_str() == Some(k))
            .and_then(|x| x["value"].as_str().map(str::to_string))
    };
    match a["type"].as_str()? {
        "bearer" => Some((
            "Authorization".into(),
            format!("Bearer {}", kv(&a["bearer"], "token")?),
        )),
        "basic" => {
            let u = kv(&a["basic"], "username").unwrap_or_default();
            let p = kv(&a["basic"], "password").unwrap_or_default();
            Some((
                "Authorization".into(),
                format!(
                    "Basic {}",
                    crate::htmlreport::base64(format!("{u}:{p}").as_bytes())
                ),
            ))
        }
        "apikey" => {
            let at = kv(&a["apikey"], "in").unwrap_or_else(|| "header".into());
            (at == "header").then_some((
                kv(&a["apikey"], "key").unwrap_or_else(|| "X-API-Key".into()),
                kv(&a["apikey"], "value").unwrap_or_default(),
            ))
        }
        _ => None,
    }
}

/// The requests of a Postman collection (format 2.0 or 2.1), in order, with the variables
/// that its test scripts set already linked.
pub fn from_postman(text: &str) -> Result<Vec<Step>, String> {
    let v: Value = serde_json::from_str(text)
        .map_err(|e| format!("not a Postman collection (not JSON: {e})"))?;
    if v.get("item").is_none() {
        return Err("not a Postman collection: it has no item list".into());
    }
    let vals: Vec<(String, String)> = v["variable"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            Some((
                x["key"].as_str()?.to_string(),
                x["value"].as_str().map(str::to_string).unwrap_or_else(|| {
                    x["value"]
                        .as_i64()
                        .map(|n| n.to_string())
                        .unwrap_or_default()
                }),
            ))
        })
        .collect();
    let mut items = Vec::new();
    postman_items(&v, &mut items);
    let script_of = |it: &Value| -> String {
        it["event"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["listen"].as_str() == Some("test"))
            .flat_map(|e| match &e["script"]["exec"] {
                Value::Array(a) => a
                    .iter()
                    .filter_map(|l| l.as_str().map(str::to_string))
                    .collect(),
                Value::String(s) => vec![s.clone()],
                _ => vec![],
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let sets: Vec<Vec<(String, String)>> = items
        .iter()
        .map(|it| postman_sets(&script_of(it)))
        .collect();
    let set_names: BTreeSet<String> = sets.iter().flatten().map(|(n, _)| n.clone()).collect();
    let coll_auth = postman_auth(&v["auth"]);
    let mut out = Vec::new();
    for (k, it) in items.iter().enumerate() {
        let rq = &it["request"];
        let (method, raw_url) = match rq {
            Value::String(u) => ("GET".to_string(), u.clone()),
            _ => (
                rq["method"].as_str().unwrap_or("GET").to_string(),
                match &rq["url"] {
                    Value::String(u) => u.clone(),
                    u => u["raw"].as_str().unwrap_or("").to_string(),
                },
            ),
        };
        let url = postman_text(&raw_url, &vals, &set_names);
        let url = if url.contains("://") {
            url
        } else if url.starts_with('/') {
            format!("http://unknown{url}")
        } else {
            format!("http://{url}")
        };
        let (origin, path) = split_url(&url);
        let mut st = Step::new(&method, &origin, &path);
        for h in rq["header"].as_array().into_iter().flatten() {
            if h["disabled"].as_bool() == Some(true) {
                continue;
            }
            if let (Some(k), Some(val)) = (h["key"].as_str(), h["value"].as_str()) {
                st.headers
                    .push((k.to_string(), postman_text(val, &vals, &set_names)));
            }
        }
        let auth = match &rq["auth"] {
            Value::Null => coll_auth.clone(),
            a if a["type"].as_str() == Some("noauth") => None,
            a => postman_auth(a),
        };
        if let Some((hk, hv)) = auth {
            if st.header(&hk).is_none() {
                st.headers.push((hk, postman_text(&hv, &vals, &set_names)));
            }
        }
        st.signed = st.header("authorization").is_some() || st.header("cookie").is_some();
        let b = &rq["body"];
        let pt = |s: &str| postman_text(s, &vals, &set_names);
        st.body = match b["mode"].as_str() {
            Some("raw") => {
                let raw = pt(b["raw"].as_str().unwrap_or(""));
                st.mime = st
                    .header("content-type")
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if b["options"]["raw"]["language"].as_str() == Some("json")
                            || serde_json::from_str::<Value>(&raw).is_ok()
                        {
                            "application/json".into()
                        } else {
                            "text/plain".into()
                        }
                    });
                body_of(&st.mime, &raw)
            }
            Some("urlencoded") => {
                st.mime = "application/x-www-form-urlencoded".into();
                Body::Form(
                    b["urlencoded"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|x| x["disabled"].as_bool() != Some(true))
                        .map(|x| {
                            (
                                x["key"].as_str().unwrap_or("").to_string(),
                                pt(x["value"].as_str().unwrap_or("")),
                            )
                        })
                        .collect(),
                )
            }
            Some("formdata") => {
                st.mime = "multipart/form-data".into();
                Body::Multipart(
                    b["formdata"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|x| x["disabled"].as_bool() != Some(true))
                        .map(|x| {
                            let file = x["type"].as_str() == Some("file");
                            Part {
                                name: x["key"].as_str().unwrap_or("").to_string(),
                                value: pt(x["value"].as_str().unwrap_or("")),
                                file: file.then(|| {
                                    x["src"]
                                        .as_str()
                                        .and_then(|s| s.rsplit('/').next())
                                        .unwrap_or("file.bin")
                                        .to_string()
                                }),
                            }
                        })
                        .collect(),
                )
            }
            _ => Body::None,
        };
        // a saved example answer, when the collection has one
        if let Some(ex) = it["response"].as_array().and_then(|a| a.first()) {
            st.status = ex["code"].as_u64().map(|c| c as u16);
            st.resp = ex["body"].as_str().map(str::to_string);
        }
        st.produces = sets[k]
            .iter()
            .map(|(n, p)| (var_name(n), p.clone()))
            .collect();
        out.push(st);
    }
    Ok(out)
}

// ------------------------------------------------------------------------------- linking

/// A field name that names an id (`id`, `uuid`, `projectId`, `team_id`, `token`, `slug`).
fn id_key(k: &str) -> bool {
    let l = k.to_ascii_lowercase();
    matches!(
        l.as_str(),
        "id" | "_id" | "uuid" | "guid" | "uid" | "key" | "slug" | "token" | "hash" | "handle"
    ) || l.ends_with("id")
        || l.ends_with("_id")
        || l.ends_with("ids")
        || l.ends_with("uuid")
        || l.ends_with("token")
        || l.ends_with("slug")
        || l.ends_with("key")
}

/// A value that looks like a generated id: a UUID, or 16 or more letters and digits with both.
fn id_like(s: &str) -> bool {
    let uuid = s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    let mixed = s.len() >= 16
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        && s.bytes().any(|c| c.is_ascii_digit())
        && s.bytes().any(|c| c.is_ascii_alphabetic());
    uuid || mixed
}

/// A value that a server generated rather than a word of the app (`root`, `admin`): four or
/// more characters without a space, with a digit, or ten or more with both cases.
fn generated(s: &str) -> bool {
    s.len() >= 4
        && !s.contains(char::is_whitespace)
        && (s.bytes().any(|c| c.is_ascii_digit())
            || (s.len() >= 10
                && s.bytes().any(|c| c.is_ascii_uppercase())
                && s.bytes().any(|c| c.is_ascii_lowercase())))
}

/// Every scalar of a JSON value with its hydo-drive path and its own key, breadth first (a
/// top-level `id` before a nested one).
fn scalars(v: &Value) -> Vec<(String, String, String, bool)> {
    let mut out = Vec::new();
    let mut q: std::collections::VecDeque<(String, String, &Value)> =
        std::collections::VecDeque::new();
    q.push_back((String::new(), String::new(), v));
    while let Some((p, key, v)) = q.pop_front() {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if k.contains('.') {
                        continue;
                    }
                    let np = if p.is_empty() {
                        k.clone()
                    } else {
                        format!("{p}.{k}")
                    };
                    q.push_back((np, k.clone(), x));
                }
            }
            Value::Array(a) => {
                for (i, x) in a.iter().enumerate().take(50) {
                    let np = if p.is_empty() {
                        i.to_string()
                    } else {
                        format!("{p}.{i}")
                    };
                    q.push_back((np, key.clone(), x));
                }
            }
            Value::String(s) => out.push((
                if p.is_empty() { ".".into() } else { p },
                key,
                s.clone(),
                false,
            )),
            Value::Number(n) => out.push((
                if p.is_empty() { ".".into() } else { p },
                key,
                n.to_string(),
                true,
            )),
            _ => {}
        }
    }
    out
}

/// The singular of a route's word (`applications` → `application`).
fn word_of(route: &str) -> String {
    let last = route
        .trim_end_matches('/')
        .rsplit('/')
        .find(|s| {
            !s.is_empty()
                && !s.starts_with('{')
                && !s.bytes().all(|c| c.is_ascii_digit())
                && !id_like(s)
                && !matches!(*s, "api" | "v1" | "v2" | "v3" | "v4" | "rest")
        })
        .unwrap_or("item");
    let w = crate::autogen::singular(last);
    if w.is_empty() {
        "item".into()
    } else {
        w
    }
}

/// A free name for a variable: `<word>` for an id, else `<word><field>`.
fn fresh_name(route: &str, field: &str, taken: &[String]) -> String {
    let w = word_of(route);
    let f: String = field
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    let base = if matches!(f.as_str(), "id" | "uuid" | "" | "location") {
        w
    } else {
        format!("{w}{f}")
    };
    let base = var_name(&base);
    std::iter::once(base.clone())
        .chain((2..50).map(|i| format!("{base}{i}")))
        .find(|n| !taken.contains(n))
        .unwrap_or(base)
}

/// One value that an answer gave.
#[derive(Debug, Clone)]
struct Given {
    value: String,
    number: bool,
    step: usize,
    path: String,
    name: String,
    /// The producer's route word (`application` for `POST /application`).
    word: String,
    used: bool,
}

/// The client's own values of a request: its path's parts, its query's values, its body's
/// scalars.
fn sent_values(st: &Step) -> BTreeSet<String> {
    let mut o = BTreeSet::new();
    let (route, query) = st.path.split_once('?').unwrap_or((&st.path, ""));
    for s in route.split('/') {
        o.insert(pct_decode(s));
    }
    for (_, v) in form_pairs(query) {
        o.insert(v);
    }
    match &st.body {
        Body::Json(v) => {
            for (_, _, s, _) in scalars(v) {
                o.insert(s);
            }
        }
        Body::Form(f) => o.extend(f.iter().map(|x| x.1.clone())),
        Body::Multipart(p) => o.extend(p.iter().map(|x| x.value.clone())),
        _ => {}
    }
    o
}

/// The word that a request's context gives a value: the path's part before it, or the key's
/// stem (`projectId` → `project`).
fn hint_of(k: &str) -> String {
    let l = k.to_ascii_lowercase();
    let stem = l
        .strip_suffix("_id")
        .or_else(|| l.strip_suffix("-id"))
        .or_else(|| l.strip_suffix("id"))
        .unwrap_or(&l);
    crate::autogen::singular(stem)
}

/// The value given before `j` that equals `s`: the one whose producer's word is `hint` when
/// several are (ids of two collections are both `3`), else the latest.
fn given_for<'a>(
    g: &'a mut [Given],
    s: &str,
    j: usize,
    number_ok: bool,
    hint: &str,
) -> Option<&'a mut Given> {
    let fits = |x: &Given| x.step < j && x.value == s && (number_ok || !x.number);
    let pick = g
        .iter()
        .rposition(|x| fits(x) && !hint.is_empty() && x.word == hint)
        .or_else(|| g.iter().rposition(fits))?;
    g.get_mut(pick)
}

fn subst_json(v: &mut Value, key: &str, g: &mut [Given], j: usize) {
    let hint = hint_of(key);
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                subst_json(x, k, g, j);
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                subst_json(x, key, g, j);
            }
        }
        Value::String(s) => {
            if s.len() >= 4 || id_key(key) {
                if let Some(x) = given_for(g, s, j, id_key(key), &hint) {
                    x.used = true;
                    *s = format!("{{{}}}", x.name);
                }
            }
        }
        Value::Number(n) => {
            if id_key(key) {
                let t = n.to_string();
                if let Some(x) = given_for(g, &t, j, true, &hint) {
                    x.used = true;
                    *v = Value::String(format!("\u{2}{}", x.name));
                }
            }
        }
        _ => {}
    }
}

/// Links the steps of a HAR file: each value that an answer gave and a later request sends
/// becomes a variable of that request, and the answer's `produces`.
pub fn link(steps: &mut [Step]) {
    let mut given: Vec<Given> = Vec::new();
    let mut sent: BTreeSet<String> = BTreeSet::new();
    for (j, st) in steps.iter_mut().enumerate() {
        if st.skip {
            continue;
        }
        let raw = sent_values(st);
        // the request: its path's parts and query values, its body, its headers
        let (route, query) = match st.path.split_once('?') {
            Some((r, q)) => (r.to_string(), Some(q.to_string())),
            None => (st.path.clone(), None),
        };
        let segs: Vec<&str> = route.split('/').collect();
        let route: Vec<String> = segs
            .iter()
            .enumerate()
            .map(|(k, seg)| {
                let d = pct_decode(seg);
                if d.is_empty() {
                    return seg.to_string();
                }
                let hint = k
                    .checked_sub(1)
                    .map(|p| crate::autogen::singular(segs[p]))
                    .unwrap_or_default();
                match given_for(&mut given, &d, j, true, &hint) {
                    Some(x) => {
                        x.used = true;
                        format!("{{{}}}", x.name)
                    }
                    None => seg.to_string(),
                }
            })
            .collect();
        let mut path = route.join("/");
        if let Some(q) = query {
            let qs: Vec<String> = q
                .split('&')
                .map(|p| match p.split_once('=') {
                    Some((k, v)) => {
                        let d = pct_decode(v);
                        let key = pct_decode(k);
                        match given_for(&mut given, &d, j, id_key(&key), &hint_of(&key)) {
                            Some(x) if !d.is_empty() => {
                                x.used = true;
                                format!("{k}={{{}}}", x.name)
                            }
                            _ => p.to_string(),
                        }
                    }
                    None => p.to_string(),
                })
                .collect();
            path = format!("{path}?{}", qs.join("&"));
        }
        st.path = path;
        match &mut st.body {
            Body::Json(v) => subst_json(v, "", &mut given, j),
            Body::Form(f) => {
                for (k, v) in f.iter_mut() {
                    if v.len() >= 4 || id_key(k) {
                        if let Some(x) = given_for(&mut given, v, j, id_key(k), &hint_of(k)) {
                            x.used = true;
                            *v = format!("{{{}}}", x.name);
                        }
                    }
                }
            }
            Body::Multipart(ps) => {
                for p in ps.iter_mut() {
                    if p.file.is_none() && (p.value.len() >= 4 || id_key(&p.name)) {
                        if let Some(x) =
                            given_for(&mut given, &p.value, j, id_key(&p.name), &hint_of(&p.name))
                        {
                            x.used = true;
                            p.value = format!("{{{}}}", x.name);
                        }
                    }
                }
            }
            _ => {}
        }
        for (k, v) in st.headers.iter_mut() {
            if k.eq_ignore_ascii_case("cookie") {
                continue;
            }
            let words: Vec<String> = v.split(' ').map(str::to_string).collect();
            let mut changed = false;
            let words: Vec<String> = words
                .into_iter()
                .map(|w| {
                    if w.len() < 8 {
                        return w;
                    }
                    match given_for(&mut given, &w, j, false, "") {
                        Some(x) => {
                            x.used = true;
                            changed = true;
                            format!("{{{}}}", x.name)
                        }
                        None => w,
                    }
                })
                .collect();
            if changed {
                *v = words.join(" ");
            }
        }
        sent.extend(raw);
        // the answer's values
        let route_now = st.route().to_string();
        // a number is no client's own value (a priority of 1 and an id of 1 are both numbers)
        let add =
            |value: String, number: bool, path: String, field: &str, given: &mut Vec<Given>| {
                if value.is_empty() || (!number && sent.contains(&value)) {
                    return;
                }
                // a string once; a number once per collection (a list that shows an id again is no
                // new item)
                let word = word_of(&route_now);
                if given
                    .iter()
                    .any(|x| x.value == value && (!number || x.word == word))
                {
                    return;
                }
                let taken: Vec<String> = given.iter().map(|x| x.name.clone()).collect();
                let name = fresh_name(&route_now, field, &taken);
                given.push(Given {
                    value,
                    number,
                    step: j,
                    path,
                    name,
                    word,
                    used: false,
                });
            };
        if let Some(t) = st.resp.as_deref() {
            if let Ok(v) = serde_json::from_str::<Value>(t) {
                for (p, key, s, number) in scalars(&v) {
                    // an answer that is one value (a new item's slug) names the item
                    let good = if number {
                        (id_key(&key) || p == ".")
                            && s.parse::<f64>().is_ok_and(|n| n >= 1.0 && n.fract() == 0.0)
                    } else {
                        (id_key(&key) && generated(&s))
                            || id_like(&s)
                            || (p == "." && s.len() >= 2 && !s.contains(' '))
                    };
                    if good {
                        add(s, number, p, &key, &mut given);
                    }
                }
            }
        }
        let loc = st
            .resp_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            .map(|(_, v)| v.clone());
        if let (Some(l), true) = (loc, st.status.is_some_and(|s| s / 100 == 2)) {
            let last = l
                .split('?')
                .next()
                .unwrap_or(&l)
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
            if !last.is_empty() {
                add(last, false, "@location".into(), "location", &mut given);
            }
        }
    }
    for x in given.into_iter().filter(|x| x.used) {
        steps[x.step].produces.push((x.name, x.path));
    }
}

// ------------------------------------------------------------------------------- the plan

/// How the plan signs in (`token` lines of hydo-drive's plan).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Json(String),
    JsonAs(String, String),
    /// Milestone 575 (tentative number): the field after a scheme word in a header of its own
    /// (`x-nd-authorization: Bearer <token>`).
    JsonAsScheme(String, String, String),
    Cookie(String),
    Auto,
}

impl Token {
    fn line(&self) -> String {
        match self {
            Token::Json(p) => format!("  token json {p}"),
            Token::JsonAs(p, h) => format!("  token json {p} as {h}"),
            Token::JsonAsScheme(p, h, sc) => format!("  token json {p} as {h} {sc}"),
            Token::Cookie(n) => format!("  token cookie {n}"),
            Token::Auto => "  token auto".into(),
        }
    }
}

/// The sign-in that the recording made.
#[derive(Debug, Clone, Default)]
pub struct Signin {
    pub login: Option<usize>,
    pub firstuser: Vec<usize>,
    pub tokens: Vec<Token>,
    /// `Authorization: Basic ...` that the requests sent (the recording's account).
    pub basic: Option<String>,
    /// The variables of the sign-in's answer that are the session.
    pub session_vars: Vec<String>,
    pub notes: Vec<String>,
    /// Milestone 575 (tentative number): the `csrf` lines of the sign-in (`pre`, before `login`)
    /// and of the session (`post`), as the rest of the line (`GET /bootstrap json csrfToken`).
    pub csrf_pre: Option<String>,
    pub csrf_post: Option<String>,
    /// The variables that the recording's CSRF tokens became, which no `setup` line makes.
    pub csrf_vars: Vec<String>,
}

const PASSWORD_KEYS: &[&str] = &["password", "passwd", "pass", "pwd", "currentpassword"];

fn password_of(b: &Body) -> Option<String> {
    let is_pw = |k: &str| {
        let l: String = k
            .to_ascii_lowercase()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        PASSWORD_KEYS.contains(&l.as_str()) || l.contains("password")
    };
    match b {
        Body::Json(v) => scalars(v)
            .into_iter()
            .find(|(_, k, s, _)| is_pw(k) && !s.is_empty())
            .map(|x| x.2),
        Body::Form(f) => f
            .iter()
            .find(|(k, v)| is_pw(k) && !v.is_empty())
            .map(|x| x.1.clone()),
        Body::Multipart(p) => p
            .iter()
            .find(|x| is_pw(&x.name) && !x.value.is_empty())
            .map(|x| x.value.clone()),
        _ => None,
    }
}

fn cookie_names(header: Option<&str>) -> Vec<String> {
    header
        .map(|c| {
            c.split(';')
                .filter_map(|p| p.trim().split_once('=').map(|x| x.0.trim().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn set_cookie_names(st: &Step) -> Vec<String> {
    st.resp_header_all("set-cookie")
        .into_iter()
        .filter_map(|c| {
            c.split(';')
                .next()?
                .split_once('=')
                .map(|x| x.0.trim().to_string())
        })
        .collect()
}

fn sessionish(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    ["sess", "auth", "token", "jwt", "sid", "login", "user"]
        .iter()
        .any(|w| l.contains(w))
}

fn csrf_name(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    l.contains("csrf") || l.contains("xsrf") || l == "authenticity_token" || l == "_token"
}

/// A route of an app's first start: its setup, the first user's sign-up.
fn first_start(route: &str) -> bool {
    let l = route.to_ascii_lowercase();
    [
        "setup",
        "install",
        "init",
        "onboard",
        "register",
        "signup",
        "sign-up",
        "sign_up",
        "first",
        "createadmin",
        "create-admin",
        "bootstrap",
        "set-password",
        "setpassword",
    ]
    .iter()
    .any(|w| l.contains(w))
}

/// Finds the sign-in among the app's steps (`app`: the indexes of the steps to the app): the
/// last request that sends a password (or basic authentication) and whose answer gives the
/// session that later requests send. The requests before it that send the same password, and
/// those of the app's first start, made the account (`firstuser`).
pub fn signin(steps: &[Step], app: &[usize]) -> Signin {
    let mut best = Signin::default();
    for (pos, _) in app.iter().enumerate() {
        let mut one = signin_at(steps, app, pos);
        if one.login.is_some() {
            one.notes.retain(|n| !n.contains("CSRF"));
            best = one;
        }
    }
    let mut s = best;
    if s.login.is_none() {
        s.notes.clear();
    }
    finish_signin(&mut s, steps, app);
    s
}

/// The sign-in at `app[pos]`, when that request is one.
fn signin_at(steps: &[Step], app: &[usize], pos: usize) -> Signin {
    let mut s = Signin::default();
    for (pos, &i) in app.iter().enumerate().skip(pos).take(1) {
        let st = &steps[i];
        if !matches!(st.method.as_str(), "POST" | "PUT" | "GET") || !st.ok() {
            continue;
        }
        let pw = password_of(&st.body);
        let basic = st
            .header("authorization")
            .filter(|a| a.to_ascii_lowercase().starts_with("basic "))
            .is_some();
        if pw.is_none() && !basic {
            continue;
        }
        if pw.is_none() && st.produces.is_empty() && set_cookie_names(st).is_empty() {
            continue;
        }
        let later: Vec<&Step> = app[pos + 1..].iter().map(|&k| &steps[k]).collect();
        let mut tokens: Vec<Token> = Vec::new();
        let mut vars: Vec<String> = Vec::new();
        for (name, path) in &st.produces {
            if path == "@location" {
                continue;
            }
            let ph = format!("{{{name}}}");
            for l in &later {
                for (h, v) in &l.headers {
                    if !v.contains(&ph) {
                        continue;
                    }
                    let auth = h.eq_ignore_ascii_case("authorization");
                    let bearer = v.trim().eq_ignore_ascii_case(&format!("bearer {ph}"));
                    // Milestone 575 (tentative number): a scheme word before the token in a header
                    // of its own (Navidrome's `x-nd-authorization: Bearer <token>`)
                    let scheme = v
                        .trim()
                        .strip_suffix(ph.as_str())
                        .map(str::trim)
                        .filter(|w| {
                            !w.is_empty()
                                && w.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                        });
                    let t = if auth && bearer {
                        Some(Token::Json(path.clone()))
                    } else if v.trim() == ph {
                        Some(Token::JsonAs(path.clone(), h.clone()))
                    } else if let Some(sc) = scheme {
                        Some(Token::JsonAsScheme(path.clone(), h.clone(), sc.to_string()))
                    } else {
                        s.notes.push(format!(
                            "the recording sent the session as `{h}: {v}`, a form that hydo-drive's plan cannot send; the plan sends `Authorization: Bearer <token>`"
                        ));
                        Some(Token::Json(path.clone()))
                    };
                    if let Some(t) = t {
                        if !tokens.contains(&t) {
                            tokens.push(t);
                        }
                        if !vars.contains(name) {
                            vars.push(name.clone());
                        }
                    }
                }
            }
        }
        if tokens.is_empty() {
            let set = set_cookie_names(st);
            let sent: Vec<String> = later
                .iter()
                .flat_map(|l| cookie_names(l.header("cookie")))
                .collect();
            let mut both: Vec<&String> = set.iter().filter(|n| sent.contains(n)).collect();
            both.sort_by_key(|n| !sessionish(n));
            if let Some(n) = both.first() {
                tokens.push(Token::Cookie((*n).clone()));
                if both.len() > 1 {
                    s.notes.push(format!(
                        "the sign-in set several cookies that later requests sent ({}); the plan keeps {n}",
                        both.iter().map(|x| x.as_str()).collect::<Vec<_>>().join(", ")
                    ));
                }
            } else if pw.is_some() && (!set.is_empty() || !st.produces.is_empty()) {
                tokens.push(Token::Auto);
            }
        }
        if tokens.len() > 1
            && tokens
                .iter()
                .any(|t| !matches!(t, Token::JsonAs(..) | Token::JsonAsScheme(..)))
        {
            tokens.truncate(1);
        }
        if tokens.is_empty() {
            continue;
        }
        s.login = Some(i);
        s.tokens = tokens;
        s.session_vars = vars;
        let pw_steps: Vec<usize> = match &pw {
            Some(p) => app[..pos]
                .iter()
                .copied()
                .filter(|&k| {
                    let f = &steps[k];
                    matches!(f.method.as_str(), "POST" | "PUT")
                        && f.ok()
                        && password_of(&f.body).as_deref() == Some(p.as_str())
                })
                .collect(),
            None => Vec::new(),
        };
        // the first start's other requests before the account's (a new document before its
        // password)
        let last_pw = pw_steps.last().copied();
        for &k in &app[..pos] {
            let f = &steps[k];
            let setup_before = last_pw.is_some_and(|l| k < l)
                && matches!(f.method.as_str(), "POST" | "PUT")
                && f.ok()
                && first_start(f.route())
                && password_of(&f.body).is_none();
            // an earlier sign-in of the session (the web page's, before the API's) made no
            // account
            let signs_in =
                !set_cookie_names(f).is_empty() && f.route().to_ascii_lowercase().contains("login");
            if (pw_steps.contains(&k) && !signs_in) || setup_before {
                s.firstuser.push(k);
            }
        }
        break;
    }
    s
}

/// The parts of the sign-in that every request shares: basic authentication and CSRF tokens.
fn finish_signin(s: &mut Signin, steps: &[Step], app: &[usize]) {
    // basic authentication that the requests send: the plan's header
    s.basic = app.iter().find_map(|&i| {
        steps[i]
            .header("authorization")
            .filter(|a| a.to_ascii_lowercase().starts_with("basic "))
            .map(|a| a.trim().to_string())
    });
    // Milestone 575 (tentative number): the page that gave the CSRF token, read again by the
    // plan's `csrf` line
    csrf_lines(s, steps, app);
    // a CSRF token that the plan cannot make again
    let csrf: BTreeSet<String> = app
        .iter()
        .flat_map(|&i| {
            let st = &steps[i];
            let mut v: Vec<String> = st
                .headers
                .iter()
                .filter(|(k, _)| csrf_name(k))
                .map(|(k, _)| k.clone())
                .collect();
            match &st.body {
                Body::Form(f) => {
                    v.extend(f.iter().filter(|(k, _)| csrf_name(k)).map(|x| x.0.clone()))
                }
                Body::Json(j) => v.extend(
                    scalars(j)
                        .into_iter()
                        .filter(|(_, k, _, _)| csrf_name(k))
                        .map(|x| x.1),
                ),
                _ => {}
            }
            v
        })
        .collect();
    let found = s.login.is_some() && (s.csrf_pre.is_some() || s.csrf_post.is_some());
    if !csrf.is_empty() && !found {
        s.notes.push(format!(
            "the app checks a CSRF token ({}), which the plan cannot fetch again: hydo-drive leaves it out, and the trial write of `hydo-drive init` says so when the app refuses",
            csrf.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
}

/// The CSRF tokens that a step sends: (header name or `None` for a body field, value).
fn csrf_uses(st: &Step) -> Vec<(Option<String>, String)> {
    let mut v: Vec<(Option<String>, String)> = st
        .headers
        .iter()
        .filter(|(k, _)| csrf_name(k) && !k.eq_ignore_ascii_case("cookie"))
        .map(|(k, x)| (Some(k.clone()), x.clone()))
        .collect();
    match &st.body {
        Body::Form(f) => v.extend(
            f.iter()
                .filter(|(k, _)| csrf_name(k))
                .map(|x| (None, x.1.clone())),
        ),
        Body::Multipart(p) => v.extend(
            p.iter()
                .filter(|x| csrf_name(&x.name))
                .map(|x| (None, x.value.clone())),
        ),
        Body::Json(j) => v.extend(
            scalars(j)
                .into_iter()
                .filter(|(_, k, _, _)| csrf_name(k))
                .map(|x| (None, x.2)),
        ),
        _ => {}
    }
    v.retain(|(_, x)| !x.is_empty());
    v
}

/// The name of the `<input>` or `<meta>` tag of an HTML page whose `value` or `content` is
/// `value`.
fn html_name_of(page: &str, value: &str) -> Option<String> {
    for q in ['"', '\''] {
        let needle = format!("{q}{value}{q}");
        let mut from = 0;
        while let Some(i) = page[from..].find(&needle) {
            let at = from + i;
            from = at + needle.len();
            let start = page[..at].rfind('<')?;
            let end = page[at..].find('>').map(|e| at + e).unwrap_or(page.len());
            let tag = &page[start..end];
            let low = tag.to_ascii_lowercase();
            if !(low.starts_with("<input") || low.starts_with("<meta")) {
                continue;
            }
            for a in ["name=", "id="] {
                let Some(k) = low.find(a) else { continue };
                if k > 0 && !tag.as_bytes()[k - 1].is_ascii_whitespace() {
                    continue;
                }
                let rest = &tag[k + a.len()..];
                let n: String = match rest.chars().next() {
                    Some(c @ ('"' | '\'')) => rest[1..].split(c).next().unwrap_or("").into(),
                    _ => rest
                        .split(|c: char| c.is_whitespace() || c == '/')
                        .next()
                        .unwrap_or("")
                        .into(),
                };
                if !n.is_empty() && !n.contains(char::is_whitespace) {
                    return Some(n);
                }
            }
        }
    }
    None
}

/// The page before step `before` whose answer gave a CSRF token: the rest of a `csrf` line of
/// hydo-drive's plan (`GET /bootstrap json csrfToken`, `GET / cookie XSRF-TOKEN`, `GET /login
/// html _token`). A token that [`link`] made a variable names its page itself.
fn csrf_source(steps: &[Step], app: &[usize], before: usize, value: &str) -> Option<String> {
    let line = |st: &Step, rest: String| Some(format!("GET {} {rest}", st.path));
    if let Some(n) = value
        .strip_prefix('{')
        .and_then(|v| v.strip_suffix('}'))
        .filter(|n| !n.contains('{'))
    {
        let (st, path) = app.iter().find_map(|&k| {
            steps[k]
                .produces
                .iter()
                .find(|(x, _)| x == n)
                .map(|(_, p)| (&steps[k], p.clone()))
        })?;
        return (st.method == "GET" && path != "@location")
            .then(|| line(st, format!("json {path}")))
            .flatten();
    }
    // a short value shows in any page by chance
    if value.len() < 8 {
        return None;
    }
    for &k in app.iter().rev().filter(|&&k| k < before) {
        let st = &steps[k];
        if st.method != "GET" || !vars_in(&st.path).is_empty() {
            continue;
        }
        for c in st.resp_header_all("set-cookie") {
            if let Some((n, v)) = c.split(';').next().and_then(|f| f.trim().split_once('=')) {
                if v == value || pct_decode(v) == value {
                    return line(st, format!("cookie {}", n.trim()));
                }
            }
        }
        let Some(t) = st.resp.as_deref().filter(|t| t.contains(value)) else {
            continue;
        };
        if let Ok(j) = serde_json::from_str::<Value>(t) {
            if let Some((p, _, _, _)) = scalars(&j).into_iter().find(|x| x.2 == value) {
                return line(st, format!("json {p}"));
            }
        } else if let Some(n) = html_name_of(t, value) {
            return line(st, format!("html {n}"));
        }
    }
    None
}

/// The `csrf` lines of the sign-in: the page of the token that the sign-in sent (`pre`), and of
/// the token that the requests after it sent (`post`).
fn csrf_lines(s: &mut Signin, steps: &[Step], app: &[usize]) {
    let Some(login) = s.login else {
        return;
    };
    let uses: Vec<(usize, String)> = app
        .iter()
        .flat_map(|&i| csrf_uses(&steps[i]).into_iter().map(move |(_, v)| (i, v)))
        .collect();
    for (_, v) in &uses {
        s.csrf_vars.extend(vars_in(v));
    }
    if let Some((i, v)) = uses.iter().find(|(i, _)| *i == login) {
        s.csrf_pre = csrf_source(steps, app, *i, v);
    }
    let post = uses
        .iter()
        .find(|(i, _)| *i > login)
        .or_else(|| uses.iter().find(|(i, _)| *i != login));
    if let Some((i, v)) = post {
        s.csrf_post = csrf_source(steps, app, *i, v);
    }
}

/// A body whose CSRF fields send the session's token, `{csrf}`.
fn with_csrf(b: &Body) -> Body {
    fn walk(v: &mut Value, key: &str) {
        match v {
            Value::Object(m) => m.iter_mut().for_each(|(k, x)| walk(x, k)),
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, key)),
            Value::String(s) if csrf_name(key) => *s = "{csrf}".into(),
            _ => {}
        }
    }
    match b {
        Body::Json(v) => {
            let mut v = v.clone();
            walk(&mut v, "");
            Body::Json(v)
        }
        Body::Form(f) => Body::Form(
            f.iter()
                .map(|(k, v)| {
                    let v = if csrf_name(k) {
                        "{csrf}".into()
                    } else {
                        v.clone()
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Body::Multipart(p) => Body::Multipart(
            p.iter()
                .map(|x| Part {
                    value: if csrf_name(&x.name) && x.file.is_none() {
                        "{csrf}".into()
                    } else {
                        x.value.clone()
                    },
                    ..x.clone()
                })
                .collect(),
        ),
        b => b.clone(),
    }
}

/// Headers that a browser or a client adds by itself, and the session's own.
fn dropped_header(k: &str) -> bool {
    let l = k.to_ascii_lowercase();
    matches!(
        l.as_str(),
        "cookie"
            | "authorization"
            | "host"
            | "content-length"
            | "connection"
            | "user-agent"
            | "origin"
            | "referer"
            | "pragma"
            | "cache-control"
            | "dnt"
            | "upgrade-insecure-requests"
            | "priority"
            | "te"
            | "if-none-match"
            | "if-modified-since"
            | "accept-encoding"
            | "accept-language"
            | "traceparent"
            | "tracestate"
            | "baggage"
            | "postman-token"
            | "x-request-id"
            | "x-requested-with"
            | "content-type"
            | "keep-alive"
    ) || l.starts_with("sec-")
        || csrf_name(&l)
}

/// Keys whose recorded text is the item's own: names, titles, texts.
const TEXT_KEYS: &[&str] = &[
    "name",
    "title",
    "content",
    "text",
    "body",
    "message",
    "description",
    "note",
    "notes",
    "comment",
    "summary",
    "label",
    "subject",
    "username",
    "email",
    "url",
    "slug",
    "caption",
    "value",
    "markdown",
    "html",
    "displayname",
    "display_name",
    "fullname",
    "full_name",
];

/// Keys whose value must differ between items (a second write with the same value is refused).
const UNIQUE_KEYS: &[&str] = &[
    "name",
    "title",
    "username",
    "login",
    "email",
    "slug",
    "handle",
    "key",
    "code",
    "path",
    "url",
    "displayname",
    "display_name",
];

fn text_key(k: &str) -> bool {
    let l = k.to_ascii_lowercase();
    TEXT_KEYS.contains(&l.as_str())
}

/// The item's value in the shape of the recorded one: an address stays an address.
fn shaped(key: &str, recorded: &str) -> String {
    let l = key.to_ascii_lowercase();
    if recorded.contains('@') && (l.contains("email") || l.contains("mail")) {
        "{v}@hydo.test".into()
    } else if recorded.starts_with("http://") || recorded.starts_with("https://") {
        "https://hydo.test/{v}".into()
    } else {
        "{v}".into()
    }
}

/// A user's text of the write: a string of a text key, not a variable, and not a password.
fn user_texts(b: &Body) -> Vec<(String, String)> {
    let ok = |k: &str, v: &str| {
        !v.is_empty()
            && !v.starts_with('{')
            && !v.starts_with('\u{2}')
            && (text_key(k) || v.contains(' '))
            && password_of(&Body::Form(vec![(k.to_string(), v.to_string())])).is_none()
    };
    match b {
        Body::Json(v) => scalars(v)
            .into_iter()
            .filter(|(_, k, s, n)| !n && ok(k, s))
            .map(|(_, k, s, _)| (k, s))
            .collect(),
        Body::Form(f) => f.iter().filter(|(k, v)| ok(k, v)).cloned().collect(),
        Body::Multipart(p) => p
            .iter()
            .filter(|x| x.file.is_none() && ok(&x.name, &x.value))
            .map(|x| (x.name.clone(), x.value.clone()))
            .collect(),
        // a text body (a note, a message) is the user's text as a whole
        Body::Raw(t) if (3..=2000).contains(&t.trim().len()) && !t.contains('{') => {
            vec![(String::new(), t.trim().to_string())]
        }
        _ => Vec::new(),
    }
}

/// The write's body with the item's values: `echo` (the text that the read showed) becomes
/// `{v}`, and every other text of a key that must differ between items gets the item's value.
fn item_body(b: &Body, echo: Option<&str>) -> Body {
    let swap = |k: &str, v: &str| -> Option<String> {
        if v.starts_with('{') || v.starts_with('\u{2}') {
            return None;
        }
        if Some(v) == echo {
            return Some(shaped(k, v));
        }
        let l = k.to_ascii_lowercase();
        (UNIQUE_KEYS.contains(&l.as_str()) && !v.is_empty()).then(|| shaped(k, v))
    };
    fn walk(v: &mut Value, key: &str, swap: &dyn Fn(&str, &str) -> Option<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    walk(x, k, swap);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, key, swap)),
            Value::String(s) => {
                if let Some(n) = swap(key, s) {
                    *s = n;
                }
            }
            _ => {}
        }
    }
    match b {
        Body::Json(v) => {
            let mut v = v.clone();
            walk(&mut v, "", &swap);
            Body::Json(v)
        }
        Body::Form(f) => Body::Form(
            f.iter()
                .map(|(k, v)| (k.clone(), swap(k, v).unwrap_or_else(|| v.clone())))
                .collect(),
        ),
        Body::Multipart(p) => Body::Multipart(
            p.iter()
                .map(|x| Part {
                    value: if x.file.is_some() {
                        x.value.clone()
                    } else {
                        swap(&x.name, &x.value).unwrap_or_else(|| x.value.clone())
                    },
                    ..x.clone()
                })
                .collect(),
        ),
        Body::Raw(t) => match echo {
            Some(e) if !e.is_empty() => Body::Raw(t.replace(e, "{v}")),
            _ => Body::Raw(t.clone()),
        },
        Body::None => Body::None,
    }
}

/// A body as the rest of a plan's request line (`form ...`, `multipart ...`, JSON, text).
fn body_text(b: &Body) -> String {
    match b {
        Body::None => String::new(),
        Body::Json(v) => {
            let t = serde_json::to_string(v).unwrap_or_default();
            // numbers that became variables: `"\u0002name"` → `{name}`
            let mut out = String::new();
            let mut rest = t.as_str();
            while let Some(i) = rest.find("\"\\u0002") {
                out.push_str(&rest[..i]);
                let after = &rest[i + 7..];
                let end = after.find('"').unwrap_or(after.len());
                out.push_str(&format!("{{{}}}", &after[..end]));
                rest = &after[(end + 1).min(after.len())..];
            }
            out.push_str(rest);
            out
        }
        Body::Form(f) => format!(
            "form {}",
            f.iter()
                .map(|(k, v)| format!("{}={}", pct_encode(k), pct_encode(v)))
                .collect::<Vec<_>>()
                .join("&")
        ),
        Body::Multipart(p) => format!(
            "multipart {}",
            p.iter()
                .map(|x| match &x.file {
                    Some(f) => {
                        let ext = f.rsplit_once('.').map(|e| e.1).unwrap_or("bin");
                        format!("{}=@{{id}}.{ext}", x.name)
                    }
                    None if x.value.contains(char::is_whitespace) => format!("{}={{v}}", x.name),
                    None => format!("{}={}", x.name, x.value),
                })
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Body::Raw(t) => t.replace(['\n', '\r'], " "),
    }
}

/// A request line of the plan: `<METHOD> /path <body>`.
fn req_line(method: &str, path: &str, b: &Body) -> String {
    let t = body_text(b);
    if t.is_empty() {
        format!("{method} {path}")
    } else {
        format!("{method} {path} {t}")
    }
}

/// Every `{name}` of a text.
fn vars_in(t: &str) -> BTreeSet<String> {
    let mut o = BTreeSet::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let n: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        // a JSON body's own brace is no variable: go on after it
        if !n.is_empty() && after[n.len()..].starts_with('}') {
            o.insert(n.clone());
            rest = &after[n.len() + 1..];
        } else {
            rest = after;
        }
    }
    o
}

fn step_vars(st: &Step) -> BTreeSet<String> {
    let mut o = vars_in(&st.path);
    o.extend(vars_in(&body_text(&st.body)));
    for (k, v) in &st.headers {
        if !dropped_header(k) {
            o.extend(vars_in(v));
        }
    }
    o.retain(|n| !matches!(n.as_str(), "v" | "id" | "sid"));
    o
}

/// A list's query with a larger page: a read of a list must hold every item that the run wrote.
fn larger_page(path: &str) -> (String, bool) {
    let Some((r, q)) = path.split_once('?') else {
        return (path.to_string(), false);
    };
    let mut changed = false;
    let qs: Vec<String> = q
        .split('&')
        .map(|p| match p.split_once('=') {
            Some((k, v))
                if matches!(
                    k.to_ascii_lowercase().as_str(),
                    "limit"
                        | "per_page"
                        | "perpage"
                        | "page_size"
                        | "pagesize"
                        | "size"
                        | "count"
                        | "take"
                        | "max"
                ) && v.parse::<u64>().is_ok_and(|n| n < 1000) =>
            {
                changed = true;
                format!("{k}=1000")
            }
            _ => p.to_string(),
        })
        .collect();
    (format!("{r}?{}", qs.join("&")), changed)
}

/// What [`plan`] made.
#[derive(Debug, Default)]
pub struct Built {
    /// The resources' lines, each from its `resource` line.
    pub text: String,
    pub resources: usize,
    /// One line per resource or per write left out: what and why.
    pub said: Vec<String>,
    /// The pages that the recording read without a sign-in, with a `2xx` answer.
    pub pages: Vec<String>,
    /// What a person should look at.
    pub notes: Vec<String>,
    /// The plan keeps names from `init` (`keep` lines).
    pub keeps: bool,
}

/// The steps to the app: those of `origin` (all when it is empty) that are requests of the app.
pub fn app_steps(steps: &[Step], origin: &str) -> Vec<usize> {
    steps
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.skip && (origin.is_empty() || s.origin == origin) && s.ok())
        .map(|(i, _)| i)
        .collect()
}

/// The origin that most requests of the recording went to.
pub fn main_origin(steps: &[Step]) -> Option<String> {
    let mut n: Vec<(String, usize)> = Vec::new();
    for s in steps.iter().filter(|s| !s.skip) {
        match n.iter_mut().find(|x| x.0 == s.origin) {
            Some(x) => x.1 += 1,
            None => n.push((s.origin.clone(), 1)),
        }
    }
    n.sort_by(|a, b| b.1.cmp(&a.1));
    n.into_iter().next().map(|x| x.0)
}

/// The resources of hydo-drive's plan from the recording's steps to the app at `addr`
/// (`service`), numbered from `r<first>`.
pub fn plan(
    steps: &[Step],
    app: &[usize],
    addr: &str,
    service: &str,
    first: usize,
    max: usize,
) -> Built {
    let mut b = Built::default();
    let si = signin(steps, app);
    for n in &si.notes {
        if !b.notes.contains(n) {
            b.notes.push(n.clone());
        }
    }
    let skip_steps: BTreeSet<usize> = si
        .login
        .into_iter()
        .chain(si.firstuser.iter().copied())
        .collect();
    // the producer of each variable
    let producer = |name: &str| -> Option<(usize, String)> {
        app.iter().find_map(|&i| {
            steps[i]
                .produces
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, p)| (i, p.clone()))
        })
    };
    let mut shapes: Vec<String> = Vec::new();
    for (pos, &w) in app.iter().enumerate() {
        if b.resources >= max {
            break;
        }
        let ws = &steps[w];
        if !matches!(ws.method.as_str(), "POST" | "PUT") || skip_steps.contains(&w) {
            continue;
        }
        let shape = format!("{} {}", ws.method, ws.route());
        if shapes.contains(&shape) {
            continue;
        }
        shapes.push(shape.clone());
        let mine: Vec<(String, String)> = ws
            .produces
            .iter()
            .filter(|(n, _)| !si.session_vars.contains(n))
            .cloned()
            .collect();
        let texts = user_texts(&ws.body);
        // the read: a GET after the write that names what the write gave, else one whose
        // answer shows the write's text
        let later = &app[pos + 1..];
        // the longest of the write's texts that the read's answer shows
        let shows = |r: usize| -> Option<String> {
            let t = steps[r].resp.as_deref()?;
            texts
                .iter()
                .filter(|(_, v)| v.len() >= 3 && t.contains(v.as_str()))
                .max_by_key(|(_, v)| v.len())
                .map(|(_, v)| v.clone())
        };
        let names_mine = |r: usize| {
            let rs = &steps[r];
            rs.method == "GET" && mine.iter().any(|(n, _)| vars_in(&rs.path).contains(n))
        };
        // a read by the write's id that shows its text, else one by its id when the recording
        // has no answers, else a list that shows the text
        let by_id = later
            .iter()
            .copied()
            .find(|&r| names_mine(r) && shows(r).is_some())
            .or_else(|| {
                later
                    .iter()
                    .copied()
                    .find(|&r| names_mine(r) && steps[r].resp.is_none())
            });
        let mut client_key: Option<String> = None;
        let (read, echo) = match by_id {
            Some(r) => (Some(r), shows(r)),
            None => {
                let listed = later.iter().copied().find(|&r| {
                    steps[r].method == "GET" && shows(r).is_some() && steps[r].route() != "/"
                });
                match listed {
                    Some(r) => (Some(r), shows(r)),
                    None => {
                        // a PUT to a key that the client chose, read at that key
                        let last = ws.route().rsplit('/').next().unwrap_or("").to_string();
                        let r = (ws.method == "PUT" && last.len() >= 2 && !last.starts_with('{'))
                            .then(|| {
                                later.iter().copied().find(|&r| {
                                    steps[r].method == "GET"
                                        && steps[r].route().split('/').any(|s| s == last)
                                })
                            })
                            .flatten();
                        if r.is_some() {
                            client_key = Some(last);
                        }
                        (r, r.and_then(shows))
                    }
                }
            }
        };
        let Some(r) = read else {
            b.said.push(format!(
                "{shape}: no resource: no later GET of the recording reads what it wrote"
            ));
            continue;
        };
        let recorded = steps[r].resp.is_some();
        if recorded && echo.is_none() && client_key.is_none() {
            b.said.push(format!(
                "{shape}: no resource: the read GET {} does not show the write's text",
                steps[r].route()
            ));
            continue;
        }
        let guess = echo.is_none();
        let echo = echo.or_else(|| {
            texts
                .iter()
                .find(|(k, _)| text_key(k))
                .or(texts.first())
                .map(|x| x.1.clone())
        });
        if echo.is_none() {
            b.said.push(format!(
                "{shape}: no resource: its body has no text to give each item its own value"
            ));
            continue;
        }
        // the sid: what the write gave that the read names
        let sid = mine
            .iter()
            .find(|(n, _)| vars_in(&steps[r].path).contains(n))
            .cloned();
        let rename = |t: &str| -> String {
            let mut t = t.to_string();
            if let Some((n, _)) = &sid {
                t = t.replace(&format!("{{{n}}}"), "{sid}");
            }
            if let Some(k) = &client_key {
                t = t
                    .split('?')
                    .enumerate()
                    .map(|(i, part)| {
                        if i > 0 {
                            return part.to_string();
                        }
                        part.split('/')
                            .map(|s| if s == k { "{id}" } else { s })
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .collect::<Vec<_>>()
                    .join("?");
            }
            t
        };
        // the setup: the producers of the variables that the write and the read need
        let mut need: BTreeSet<String> = step_vars(ws);
        need.extend(step_vars(&steps[r]));
        if let Some((n, _)) = &sid {
            need.remove(n);
        }
        for v in si.session_vars.iter().chain(&si.csrf_vars) {
            need.remove(v);
        }
        let mut setup: BTreeSet<usize> = BTreeSet::new();
        let mut keeps: Vec<(usize, String, String)> = Vec::new();
        let mut todo: Vec<String> = need.into_iter().collect();
        let mut unknown: Vec<String> = Vec::new();
        while let Some(n) = todo.pop() {
            match producer(&n) {
                Some((p, path)) if p != w && !skip_steps.contains(&p) => {
                    if !keeps.iter().any(|(_, k, _)| *k == n) {
                        keeps.push((p, n.clone(), path));
                    }
                    if setup.insert(p) {
                        for m in step_vars(&steps[p]) {
                            if !si.session_vars.contains(&m) {
                                todo.push(m);
                            }
                        }
                    }
                }
                Some(_) => {}
                None => unknown.push(n),
            }
        }
        if !unknown.is_empty() {
            b.said.push(format!(
                "{shape}: no resource: it sends values that no answer of the recording gave ({})",
                unknown.join(", ")
            ));
            continue;
        }
        if keeps.iter().any(|(_, _, p)| p == "@location") {
            b.said.push(format!(
                "{shape}: no resource: a request before it gave an id only in its Location header, which a plan's `keep` cannot read"
            ));
            continue;
        }
        // the lines
        let id = format!("r{}", first + b.resources);
        let mut l: Vec<String> = Vec::new();
        l.push(format!(
            "# from the recording: {} {} ({}), read by GET {} ({})",
            ws.method,
            ws.route(),
            ws.status
                .map(|s| s.to_string())
                .unwrap_or_else(|| "no answer recorded".into()),
            steps[r].route(),
            steps[r]
                .status
                .map(|s| s.to_string())
                .unwrap_or_else(|| "no answer recorded".into()),
        ));
        l.push(format!("resource {id} http {addr}"));
        l.push(format!("  service {service}"));
        if let Some(basic) = &si.basic {
            l.push(format!("  header Authorization: {basic}"));
        }
        let ctype = |st: &Step| match &st.body {
            Body::Json(_) => Some("application/json".to_string()),
            Body::Raw(_) => Some(
                st.mime
                    .split(';')
                    .next()
                    .unwrap_or("text/plain")
                    .trim()
                    .to_string(),
            ),
            _ => None,
        };
        if let Some(ct) = ctype(ws).or_else(|| si.login.and_then(|k| ctype(&steps[k]))) {
            l.push(format!("  header Content-Type: {ct}"));
        }
        let mut seen_h: Vec<String> = Vec::new();
        // Milestone 575 (tentative number): the session's CSRF token, when the write, its read
        // or the sign-in sends one
        let login_csrf = si.login.map(|k| csrf_uses(&steps[k])).unwrap_or_default();
        let mine_csrf: Vec<(Option<String>, String)> = csrf_uses(ws)
            .into_iter()
            .chain(csrf_uses(&steps[r]))
            .collect();
        let pre = si.csrf_pre.as_ref().filter(|_| !login_csrf.is_empty());
        let post = si.csrf_post.as_ref().filter(|_| !mine_csrf.is_empty());
        let csrf_on = pre.is_some() || post.is_some();
        if csrf_on {
            let named: Vec<&String> = login_csrf
                .iter()
                .filter(|_| pre.is_some())
                .chain(mine_csrf.iter().filter(|_| post.is_some()))
                .filter_map(|(h, _)| h.as_ref())
                .collect();
            for h in named {
                if !seen_h.contains(&h.to_ascii_lowercase()) {
                    seen_h.push(h.to_ascii_lowercase());
                    l.push(format!("  header {h}: {{csrf}}"));
                }
            }
        }
        // Milestone 575 (tentative number): a recorded idempotency key becomes the retry
        // tester's lines (Milestone 566), and each write sends its item's own key
        let idem = ws
            .headers
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase().contains("idempotency"))
            .map(|(k, _)| k.clone())
            .filter(|_| ws.method == "POST");
        for (k, v) in &ws.headers {
            if dropped_header(k)
                || seen_h.contains(&k.to_ascii_lowercase())
                || k.to_ascii_lowercase().contains("idempotency")
            {
                continue;
            }
            // a browser's own Accept stays out; an API's (`application/json`) stays in
            if k.eq_ignore_ascii_case("accept") && (v.contains("text/html") || v.trim() == "*/*") {
                continue;
            }
            // Milestone 575 (tentative number): a header whose value is a kept name (an app's
            // key that a setup request gave) goes with its `{name}`; the session's stay out
            let vars = vars_in(v);
            if vars.iter().any(|n| si.session_vars.contains(n)) {
                continue;
            }
            seen_h.push(k.to_ascii_lowercase());
            l.push(format!("  header {k}: {v}"));
        }
        // Milestone 575 (tentative number): a multipart form without a file goes as a multipart
        // form (hydo-drive sends one for any request line); one with a value that a plan's
        // multipart line cannot hold (a space, an empty value) goes as a URL-encoded form
        let form_of = |st: &Step, csrf: bool| {
            let b = if csrf {
                with_csrf(&st.body)
            } else {
                st.body.clone()
            };
            match &b {
                Body::Multipart(ps)
                    if ps.iter().all(|x| x.file.is_none())
                        && ps.iter().all(|x| {
                            !x.value.is_empty()
                                && !x.value.contains(char::is_whitespace)
                                && !x.name.contains(char::is_whitespace)
                        }) =>
                {
                    format!(
                        "{} {} multipart {}",
                        st.method,
                        st.path,
                        ps.iter()
                            .map(|x| format!("{}={}", x.name, x.value))
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                }
                Body::Multipart(ps) if ps.iter().all(|x| x.file.is_none()) => req_line(
                    &st.method,
                    &st.path,
                    &Body::Form(
                        ps.iter()
                            .map(|x| (x.name.clone(), x.value.clone()))
                            .collect(),
                    ),
                ),
                b => req_line(&st.method, &st.path, b),
            }
        };
        for &f in &si.firstuser {
            l.push(format!("  firstuser {}", form_of(&steps[f], false)));
        }
        if let Some(k) = si.login {
            if let Some(c) = pre {
                l.push(format!("  csrf {c}"));
            }
            l.push(format!("  login {}", form_of(&steps[k], pre.is_some())));
            for t in &si.tokens {
                l.push(t.line());
            }
            if let Some(c) = post {
                l.push(format!("  csrf {c}"));
            }
        }
        for &p in &setup {
            l.push(format!("  setup {}", form_of(&steps[p], false)));
            for (_, n, path) in keeps.iter().filter(|(q, _, _)| *q == p) {
                l.push(format!("  keep {n} {path}"));
                b.keeps = true;
            }
        }
        let wb = item_body(
            &if post.is_some() {
                with_csrf(&ws.body)
            } else {
                ws.body.clone()
            },
            echo.as_deref(),
        );
        l.push(format!(
            "  write {}",
            rename(&req_line(&ws.method, &ws.path, &wb))
        ));
        match (&sid, &client_key) {
            (Some((_, p)), _) if p == "@location" => l.push("  sid location".into()),
            (Some((_, p)), _) => l.push(format!("  sid json {p}")),
            _ => l.push("  sid client".into()),
        }
        let rs = &steps[r];
        let (rpath, larger) = if sid.is_none() && client_key.is_none() {
            larger_page(&rs.path)
        } else {
            (rs.path.clone(), false)
        };
        l.push(format!("  read {}", rename(&rpath)));
        if guess {
            l.push("  guess".into());
        }
        if let Some(h) = &idem {
            l.push(format!("  idempotency header {h}"));
            l.push(crate::autogen::RETRY_LINE.into());
        }
        b.text.push_str(&l.join("\n"));
        b.text.push('\n');
        b.resources += 1;
        let mut why = format!(
            "resource {id}, from the recording: {} {} read back by GET {}",
            ws.method,
            ws.route(),
            rs.route()
        );
        if let Some(k) = si.login {
            why.push_str(&format!(
                ", signed in as the recording did ({} {})",
                steps[k].method,
                steps[k].route()
            ));
        }
        if !setup.is_empty() {
            why.push_str(&format!(
                ", after {} setup request{}",
                setup.len(),
                if setup.len() == 1 { "" } else { "s" }
            ));
        }
        if let Some(h) = &idem {
            why.push_str(&format!(
                ", retried with the same key after the faults (the recording sent {h})"
            ));
        }
        if csrf_on {
            why.push_str(", with the session's CSRF token");
        }
        if larger {
            why.push_str(", with a page of 1000 items for the list");
        } else if sid.is_none() && client_key.is_none() {
            why.push_str(", by its list (a list that pages may miss items past its first page)");
        }
        if guess {
            why.push_str("; the recording has no answer to show which text the read holds, so the plan guesses");
        }
        b.said.push(why);
    }
    // the pages that the recording read without a sign-in: no cookie, no `Authorization`, and no
    // header of its own that carries a session (Navidrome's `x-nd-authorization`)
    let session_header = |st: &Step| {
        st.headers.iter().any(|(k, v)| {
            let l = k.to_ascii_lowercase();
            !vars_in(v).is_empty()
                || ["auth", "token", "session", "key", "jwt"]
                    .iter()
                    .any(|w| l.contains(w))
        })
    };
    let mut pages: Vec<String> = Vec::new();
    for &i in app {
        let st = &steps[i];
        if st.method == "GET"
            && !st.signed
            && !session_header(st)
            && st.status.is_some_and(|s| s / 100 == 2)
            && vars_in(&st.path).is_empty()
            && !pages.contains(&st.path)
            && pages.len() < 5
        {
            pages.push(st.path.clone());
        }
    }
    b.pages = pages;
    b
}

/// `checks/eventually_traffic_pages`: each page that the recording read without a sign-in
/// answers `2xx` again after the faults end.
pub fn pages_check(addr: &str, pages: &[String]) -> Option<String> {
    if pages.is_empty() {
        return None;
    }
    let mut t = String::from(
        "#!/bin/sh\n# hydo: within=180 after=heal poll=2\n# hydo-msg: the pages that the recording read without a sign-in answer 2xx again after the faults end\n# (hydo onboard --from-har, docs/design/traffic-workloads.md)\n",
    );
    for p in pages {
        let q = p.replace('\'', "'\\''");
        t.push_str(&format!(
            "hydo-drive ready http {addr} '{q}' || {{ echo 'GET {q} does not answer 2xx'; exit 1; }}\n"
        ));
    }
    t.push_str("echo 'every recorded page answers 2xx'\n");
    Some(t)
}

// ------------------------------------------------------------------------------- the CLI

/// The recording that `hydo onboard` was given.
#[derive(Debug, Clone)]
pub struct Recording {
    /// `--from-har FILE` or `--from-postman FILE`, as said.
    pub label: String,
    pub steps: Vec<Step>,
    /// `--service NAME`: the service that the recording's requests go to.
    pub service: Option<String>,
}

/// Reads `--from-har FILE` (`har`) or `--from-postman FILE`.
pub fn load(path: &Path, har: bool, service: Option<String>) -> Result<Recording, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let steps = if har {
        let mut s = from_har(&text)?;
        link(&mut s);
        s
    } else {
        from_postman(&text)?
    };
    Ok(Recording {
        label: format!(
            "{} {}",
            if har { "--from-har" } else { "--from-postman" },
            path.display()
        ),
        steps,
        service,
    })
}

static CURRENT: std::sync::Mutex<Option<Recording>> = std::sync::Mutex::new(None);

/// Sets the recording that `hydo onboard --auto` uses in place of its guesses.
pub fn set_current(r: Option<Recording>) {
    if let Ok(mut c) = CURRENT.lock() {
        *c = r;
    }
}

/// The recording of this `hydo onboard`, when it was given one.
pub fn current() -> Option<Recording> {
    CURRENT.lock().ok().and_then(|c| c.clone())
}

/// The service that the recording's main origin is: `--service`, else the service whose port
/// or name the origin names; `fallback` when only one service could be meant.
pub fn target<'a>(rec: &Recording, svcs: &'a [Svc]) -> Result<Option<&'a Svc>, String> {
    if let Some(n) = &rec.service {
        return svcs
            .iter()
            .find(|s| s.name == *n)
            .map(Some)
            .ok_or_else(|| format!("--service {n}: no such service in hydo/hydo.yaml"));
    }
    let Some(origin) = main_origin(&rec.steps) else {
        return Ok(None);
    };
    let (host, port) = origin.rsplit_once(':').unwrap_or((&origin, ""));
    let port: Option<u16> = port.parse().ok();
    let by_name = svcs
        .iter()
        .find(|s| s.port.is_some() && (s.name == host || s.addr.as_deref() == Some(host)));
    let by_port = svcs.iter().find(|s| port.is_some() && s.port == port);
    Ok(by_name.or(by_port))
}

/// The plan's text for one service: settle and the resources.
pub fn plan_for(rec: &Recording, s: &Svc, first: usize) -> Built {
    let origin = main_origin(&rec.steps).unwrap_or_default();
    let app = app_steps(&rec.steps, &origin);

    let addr = format!(
        "{}:{}",
        s.addr.clone().unwrap_or_else(|| "127.0.0.1".into()),
        s.port.unwrap_or(80)
    );
    plan(&rec.steps, &app, &addr, &s.name, first, 4)
}

/// `hydo onboard DIR --from-har FILE` on a folder that has hydo/hydo.yaml: writes the plan of
/// the recording, the commands and the checks that drive it, and the pages' check. Returns the
/// lines to print.
pub fn add_to_folder(dir: &Path, rec: &Recording) -> Result<Vec<String>, String> {
    let hydo = dir.join("hydo");
    let yaml_path = hydo.join("hydo.yaml");
    let yaml =
        std::fs::read_to_string(&yaml_path).map_err(|e| format!("{}: {e}", yaml_path.display()))?;
    let plan_path = hydo.join("workload/helper_drive.conf");
    if let Ok(t) = std::fs::read_to_string(&plan_path) {
        if crate::autogen::plan_has_resource(&t) {
            return Err(format!(
                "{} has a plan with resources already: move it away to make the plan from {} instead",
                plan_path.display(),
                rec.label
            ));
        }
    }
    let svcs = crate::autogen::services(&yaml)?;
    let s = match target(rec, &svcs)? {
        Some(s) => s,
        None => {
            let with_port: Vec<&Svc> = svcs
                .iter()
                .filter(|s| s.port.is_some() && !crate::autogen::infra(&s.image))
                .collect();
            match with_port.as_slice() {
                [one] => *one,
                _ => {
                    return Err(format!(
                        "the recording's requests go to {}, which names no service of hydo/hydo.yaml by its port or name: name it with --service <service>",
                        main_origin(&rec.steps).unwrap_or_else(|| "no origin".into())
                    ))
                }
            }
        }
    };
    let built = plan_for(rec, s, 0);
    let mut said: Vec<String> = Vec::new();
    for l in &built.said {
        said.push(format!("{}: {l}", s.name));
    }
    for n in &built.notes {
        said.push(format!("{}: note: {n}", s.name));
    }
    if built.resources == 0 {
        return Err(format!(
            "the recording gave no resource: {}",
            if built.said.is_empty() {
                "it has no POST or PUT to the app".to_string()
            } else {
                built.said.join("; ")
            }
        ));
    }
    let plan = format!(
        "# The plan of hydo-drive, made by `hydo onboard {}` (docs/design/traffic-workloads.md):\n\
         # one resource per kind of write of the recorded session, signed in as the session did.\n\
         settle 60\n{}",
        rec.label, built.text
    );
    let mut have: Vec<(String, String)> = Vec::new();
    for d in ["workload", "checks"] {
        if let Ok(rd) = std::fs::read_dir(hydo.join(d)) {
            for e in rd.flatten() {
                if let Ok(t) = std::fs::read_to_string(e.path()) {
                    have.push((format!("{d}/{}", e.file_name().to_string_lossy()), t));
                }
            }
        }
    }
    let mut files = crate::autogen::complete_drive(&plan, &yaml, &have);
    let addr = format!(
        "{}:{}",
        s.addr.clone().unwrap_or_else(|| "127.0.0.1".into()),
        s.port.unwrap_or(80)
    );
    if let Some(c) = pages_check(&addr, &built.pages) {
        files.push(("checks/eventually_traffic_pages".into(), c));
    }
    // the kept names stay for the run and its recovery boot (`test.first_records`)
    if built.keeps {
        let cur = files
            .iter()
            .find(|(p, _)| p == "hydo.yaml")
            .map(|x| x.1.clone())
            .unwrap_or_else(|| yaml.clone());
        if !cur.contains("first_records:") {
            let t = with_first_records(&cur);
            files.retain(|(p, _)| p != "hydo.yaml");
            files.push(("hydo.yaml".into(), t));
        }
    }
    std::fs::create_dir_all(hydo.join("workload")).map_err(|e| e.to_string())?;
    std::fs::write(&plan_path, &plan).map_err(|e| format!("{}: {e}", plan_path.display()))?;
    said.push("wrote hydo/workload/helper_drive.conf".into());
    for (p, t) in &files {
        let path = hydo.join(p);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&path, t).map_err(|e| format!("{}: {e}", path.display()))?;
        #[cfg(unix)]
        if !p.ends_with(".yaml") && !p.ends_with(".conf") {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        }
        said.push(format!("wrote hydo/{p}"));
    }
    Ok(said)
}

/// The manifest with `first_records: true` in its `test:` block (a new block when it has none).
pub fn with_first_records(yaml: &str) -> String {
    let line = "  first_records: true   # hydo-drive init's kept names ($HYDO_OUTCOMES) stay for the run and its recovery boot";
    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for l in yaml.lines() {
        out.push(l.to_string());
        if !done && l.trim_end() == "test:" {
            out.push(line.to_string());
            done = true;
        }
    }
    let mut t = out.join("\n");
    t.push('\n');
    if !done {
        t.push_str("test:\n");
        t.push_str(line);
        t.push('\n');
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<(&str, &str)>,
        status: u16,
        resp_headers: &[(&str, &str)],
        resp: &str,
    ) -> Value {
        let h = |x: &[(&str, &str)]| -> Value {
            Value::Array(
                x.iter()
                    .map(|(k, v)| serde_json::json!({"name": k, "value": v}))
                    .collect(),
            )
        };
        let mut rq = serde_json::json!({"method": method, "url": url, "headers": h(headers)});
        if let Some((m, t)) = body {
            rq["postData"] = serde_json::json!({"mimeType": m, "text": t});
        }
        serde_json::json!({
            "request": rq,
            "response": {"status": status, "headers": h(resp_headers),
                         "content": {"mimeType": "application/json", "text": resp}}
        })
    }

    fn har(entries: Vec<Value>) -> String {
        serde_json::json!({"log": {"version": "1.2", "entries": entries}}).to_string()
    }

    fn built(text: &str) -> Built {
        let mut s = from_har(text).unwrap();
        link(&mut s);
        let o = main_origin(&s).unwrap();
        let app = app_steps(&s, &o);
        plan(&s, &app, "10.89.0.11:80", "app", 0, 4)
    }

    #[test]
    fn urls_split_into_origin_and_path() {
        assert_eq!(
            split_url("http://localhost:8080/api/x?a=1#f"),
            ("localhost:8080".into(), "/api/x?a=1".into())
        );
        assert_eq!(
            split_url("https://Example.com"),
            ("example.com:443".into(), "/".into())
        );
        assert_eq!(pct_decode("a%20b+c"), "a b c");
    }

    #[test]
    fn a_bearer_session_with_a_parent_and_a_read_by_id() {
        let t = har(vec![
            entry(
                "GET",
                "http://localhost:8080/",
                &[],
                None,
                200,
                &[],
                "<html>",
            ),
            entry(
                "GET",
                "http://localhost:8080/assets/app.js",
                &[],
                None,
                200,
                &[],
                "",
            ),
            entry(
                "POST",
                "http://localhost:8080/api/auth/login",
                &[("Content-Type", "application/json")],
                Some((
                    "application/json",
                    r#"{"email":"a@b.c","password":"pw-123456"}"#,
                )),
                200,
                &[],
                r#"{"data":{"access_token":"eyJhbGciOiJIUzI1NiJ9abc123"}}"#,
            ),
            entry(
                "POST",
                "http://localhost:8080/api/projects",
                &[("Authorization", "Bearer eyJhbGciOiJIUzI1NiJ9abc123")],
                Some(("application/json", r#"{"name":"Home"}"#)),
                201,
                &[],
                r#"{"id":"0b6a3c4e-1111-4222-8333-944445555666","name":"Home"}"#,
            ),
            entry(
                "POST",
                "http://localhost:8080/api/projects/0b6a3c4e-1111-4222-8333-944445555666/tasks",
                &[("Authorization", "Bearer eyJhbGciOiJIUzI1NiJ9abc123")],
                Some((
                    "application/json",
                    r#"{"title":"Buy milk","done":false,"projectId":"0b6a3c4e-1111-4222-8333-944445555666"}"#,
                )),
                201,
                &[],
                r#"{"id":42,"title":"Buy milk"}"#,
            ),
            entry(
                "GET",
                "http://localhost:8080/api/tasks/42",
                &[("Authorization", "Bearer eyJhbGciOiJIUzI1NiJ9abc123")],
                None,
                200,
                &[],
                r#"{"id":42,"title":"Buy milk","done":false}"#,
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.resources, 1, "{:#?}", b);
        assert!(
            b.text.contains(
                "  login POST /api/auth/login {\"email\":\"a@b.c\",\"password\":\"pw-123456\"}"
            ),
            "{}",
            b.text
        );
        assert!(
            b.text.contains("  token json data.access_token"),
            "{}",
            b.text
        );
        assert!(
            b.text
                .contains("  setup POST /api/projects {\"name\":\"Home\"}"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  keep project id"), "{}", b.text);
        assert!(
            b.text.contains(
                "  write POST /api/projects/{project}/tasks {\"title\":\"{v}\",\"done\":false,\"projectId\":\"{project}\"}"
            ),
            "{}",
            b.text
        );
        assert!(b.text.contains("  sid json id"), "{}", b.text);
        assert!(b.text.contains("  read /api/tasks/{sid}"), "{}", b.text);
        assert!(
            !b.text.contains("Bearer eyJ"),
            "the recorded token stays out: {}",
            b.text
        );
        assert_eq!(b.pages, vec!["/".to_string()]);
        // the plan parses as hydo-drive's
        let plan = format!("settle 60\n{}", b.text);
        assert!(plan.lines().any(|l| l == "resource r0 http 10.89.0.11:80"));
    }

    #[test]
    fn a_cookie_session_with_a_first_user_and_a_list_read() {
        let t = har(vec![
            entry(
                "POST",
                "http://app:3000/api/setup",
                &[],
                Some((
                    "application/json",
                    r#"{"username":"admin","password":"s3cret-pw"}"#,
                )),
                200,
                &[],
                r#"{"ok":true}"#,
            ),
            entry(
                "POST",
                "http://app:3000/api/login",
                &[],
                Some((
                    "application/x-www-form-urlencoded",
                    "username=admin&password=s3cret-pw",
                )),
                302,
                &[
                    ("Set-Cookie", "session=abc123def456; Path=/; HttpOnly"),
                    ("Location", "/"),
                ],
                "",
            ),
            entry(
                "POST",
                "http://app:3000/api/notes",
                &[("Cookie", "session=abc123def456"), ("X-CSRF-Token", "tok")],
                Some((
                    "application/json",
                    r#"{"content":"hello world","pinned":false}"#,
                )),
                200,
                &[],
                r#"{"ok":true}"#,
            ),
            entry(
                "GET",
                "http://app:3000/api/notes?limit=20",
                &[("Cookie", "session=abc123def456")],
                None,
                200,
                &[],
                r#"[{"content":"hello world"}]"#,
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.resources, 1, "{:#?}", b);
        assert!(
            b.text.contains(
                "  firstuser POST /api/setup {\"username\":\"admin\",\"password\":\"s3cret-pw\"}"
            ),
            "{}",
            b.text
        );
        assert!(
            b.text
                .contains("  login POST /api/login form username=admin&password=s3cret-pw"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  token cookie session"), "{}", b.text);
        assert!(
            b.text
                .contains("  write POST /api/notes {\"content\":\"{v}\",\"pinned\":false}"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  sid client"), "{}", b.text);
        assert!(
            b.text.contains("  read /api/notes?limit=1000"),
            "{}",
            b.text
        );
        assert!(!b.text.contains("X-CSRF-Token"), "{}", b.text);
        assert!(b.notes.iter().any(|n| n.contains("CSRF")), "{:?}", b.notes);
    }

    #[test]
    fn a_token_from_a_setup_answer_goes_into_a_later_query() {
        // an application's token that a message is sent with (a push-notification server)
        let basic = "Basic YWRtaW46YWRtaW4=";
        let t = har(vec![
            entry(
                "POST",
                "http://localhost:8080/application",
                &[("Authorization", basic)],
                Some((
                    "application/json",
                    r#"{"name":"Groceries","description":"shop"}"#,
                )),
                200,
                &[],
                r#"{"id":3,"token":"AJk2mVv0Zq.wN1x","name":"Groceries"}"#,
            ),
            entry(
                "POST",
                "http://localhost:8080/message?token=AJk2mVv0Zq.wN1x",
                &[],
                Some((
                    "application/json",
                    r#"{"title":"Milk","message":"buy some milk","priority":5}"#,
                )),
                200,
                &[],
                r#"{"id":11,"appid":3,"message":"buy some milk"}"#,
            ),
            entry(
                "GET",
                "http://localhost:8080/application/3/message?limit=100",
                &[("Authorization", basic)],
                None,
                200,
                &[],
                r#"{"messages":[{"id":11,"message":"buy some milk","title":"Milk"}]}"#,
            ),
            entry(
                "GET",
                "http://localhost:8080/application",
                &[("Authorization", basic)],
                None,
                200,
                &[],
                r#"[{"id":3,"name":"Groceries","description":"shop"}]"#,
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.resources, 2, "{:#?}", b);
        assert!(
            b.text
                .contains("  header Authorization: Basic YWRtaW46YWRtaW4="),
            "{}",
            b.text
        );
        // the application: read through the list
        assert!(
            b.text
                .contains("  write POST /application {\"name\":\"{v}\",\"description\":\"shop\"}"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  read /application\n"), "{}", b.text);
        // the message: its application made once by init, its token kept
        assert!(
            b.text.contains("  keep applicationtoken token"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  keep application id"), "{}", b.text);
        assert!(b.text.contains("  write POST /message?token={applicationtoken} {\"title\":\"{v}\",\"message\":\"{v}\",\"priority\":5}"), "{}", b.text);
        assert!(
            b.text
                .contains("  read /application/{application}/message?limit=1000"),
            "{}",
            b.text
        );
    }

    // Milestone 575 (tentative number): the request steps that hydo-drive's plan says since then

    #[test]
    fn a_bearer_token_in_a_header_of_its_own_and_a_key_in_a_header() {
        // a music server's session as `x-nd-authorization: Bearer <token>`, an app key that a
        // setup answer gives and the write sends in a header, and an idempotency key
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZG1pbiJ9.sig123";
        let nd = format!("Bearer {jwt}");
        let t = har(vec![
            entry(
                "POST",
                "http://localhost:4533/auth/createAdmin",
                &[("Content-Type", "application/json")],
                Some((
                    "application/json",
                    r#"{"username":"admin","password":"admin-pass-1"}"#,
                )),
                200,
                &[],
                r#"{"id":"u1","token":"eyJhbGciOiJIUzI1NiJ9.first.sig000"}"#,
            ),
            entry(
                "POST",
                "http://localhost:4533/auth/login",
                &[("Content-Type", "application/json")],
                Some((
                    "application/json",
                    r#"{"username":"admin","password":"admin-pass-1"}"#,
                )),
                200,
                &[],
                &format!(r#"{{"id":"u1","token":"{jwt}"}}"#),
            ),
            entry(
                "POST",
                "http://localhost:4533/api/app",
                &[("x-nd-authorization", &nd)],
                Some(("application/json", r#"{"name":"player"}"#)),
                200,
                &[],
                r#"{"id":"a1","key":"Kx81mQ2pZr7"}"#,
            ),
            entry(
                "POST",
                "http://localhost:4533/api/playlist",
                &[
                    ("x-nd-authorization", &nd),
                    ("X-App-Key", "Kx81mQ2pZr7"),
                    ("Idempotency-Key", "6f1c0b9e-2b8a-4c7e-9d1f-0a2b3c4d5e6f"),
                    ("x-nd-client-unique-id", "c-1"),
                ],
                Some(("application/json", r#"{"name":"Road trip","public":true}"#)),
                200,
                &[],
                r#"{"id":"7iwnopzlxgwURJEisOP1Xa"}"#,
            ),
            entry(
                "GET",
                "http://localhost:4533/api/playlist/7iwnopzlxgwURJEisOP1Xa",
                &[("x-nd-authorization", &nd)],
                None,
                200,
                &[],
                r#"{"id":"7iwnopzlxgwURJEisOP1Xa","name":"Road trip"}"#,
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.resources, 1, "{:#?}", b);
        assert!(
            b.text
                .contains("  token json token as x-nd-authorization Bearer\n"),
            "{}",
            b.text
        );
        assert!(b.notes.is_empty(), "{:?}", b.notes);
        assert!(
            b.text.contains("  firstuser POST /auth/createAdmin"),
            "{}",
            b.text
        );
        assert!(
            b.text.contains("  header X-App-Key: {appkey}\n"),
            "{}",
            b.text
        );
        assert!(
            b.text
                .contains("  setup POST /api/app {\"name\":\"player\"}\n  keep appkey key\n"),
            "{}",
            b.text
        );
        assert!(
            b.text.contains("  header x-nd-client-unique-id: c-1\n"),
            "{}",
            b.text
        );
        assert!(!b.text.contains("  header Idempotency-Key:"), "{}", b.text);
        assert!(
            b.text
                .contains("  idempotency header Idempotency-Key\n  retry 60 4"),
            "{}",
            b.text
        );
        assert!(!b.text.contains(jwt), "{}", b.text);
        assert!(
            b.said
                .iter()
                .any(|x| x.contains("retried with the same key")),
            "{:?}",
            b.said
        );
    }

    #[test]
    fn csrf_tokens_from_a_json_page_and_a_form_s_input() {
        let tok = "95e7c8f3328ad00bd8cea2129bb4e403.d2b09";
        let html_tok = "Wq8zL1v0aB3cD5eF7gH9";
        let page = format!(
            r#"<html><form method="post"><input type="hidden" name="_token" value="{html_tok}"><input name="password" type="password"></form></html>"#
        );
        let t = har(vec![
            entry(
                "GET",
                "http://localhost:8080/login",
                &[],
                None,
                200,
                &[],
                &page,
            ),
            entry(
                "POST",
                "http://localhost:8080/login",
                &[("Content-Type", "application/x-www-form-urlencoded")],
                Some((
                    "application/x-www-form-urlencoded",
                    &format!("_token={html_tok}&password=notes-pass-1"),
                )),
                302,
                &[
                    (
                        "Set-Cookie",
                        "app.sid=s%3Aabcdef0123456789; Path=/; HttpOnly",
                    ),
                    ("Location", "/"),
                ],
                "",
            ),
            entry(
                "GET",
                "http://localhost:8080/bootstrap",
                &[("Cookie", "app.sid=s%3Aabcdef0123456789")],
                None,
                200,
                &[],
                &format!(r#"{{"loggedIn":true,"csrfToken":"{tok}"}}"#),
            ),
            entry(
                "POST",
                "http://localhost:8080/api/notes",
                &[
                    ("Cookie", "app.sid=s%3Aabcdef0123456789"),
                    ("x-csrf-token", tok),
                    ("Content-Type", "application/json"),
                ],
                Some((
                    "application/json",
                    r#"{"title":"Trip packing list","type":"text"}"#,
                )),
                200,
                &[],
                r#"{"note":{"noteId":"0HIDns83bDVb"}}"#,
            ),
            entry(
                "GET",
                "http://localhost:8080/api/notes/0HIDns83bDVb",
                &[
                    ("Cookie", "app.sid=s%3Aabcdef0123456789"),
                    ("x-csrf-token", tok),
                ],
                None,
                200,
                &[],
                r#"{"noteId":"0HIDns83bDVb","title":"Trip packing list"}"#,
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.resources, 1, "{:#?}", b);
        let want = [
            "  csrf GET /login html _token\n  login POST /login form _token={csrf}&password=notes-pass-1\n  token cookie app.sid\n  csrf GET /bootstrap json csrfToken\n",
            "  header x-csrf-token: {csrf}\n",
            "  write POST /api/notes {\"title\":\"{v}\",\"type\":\"text\"}\n",
            "  sid json note.noteId\n  read /api/notes/{sid}\n",
        ];
        for w in want {
            assert!(b.text.contains(w), "{w}\n{}", b.text);
        }
        assert!(!b.text.contains("setup GET /bootstrap"), "{}", b.text);
        assert!(
            !b.text.contains(tok) && !b.text.contains(html_tok),
            "{}",
            b.text
        );
        assert!(!b.notes.iter().any(|n| n.contains("CSRF")), "{:?}", b.notes);
        // the HTML reader of the converter
        assert_eq!(html_name_of(&page, html_tok).as_deref(), Some("_token"));
        assert_eq!(
            html_name_of("<meta content='m1234567' name=csrf-token>", "m1234567").as_deref(),
            Some("csrf-token")
        );
        assert_eq!(html_name_of("<p>Wq8zL1v0aB3cD5eF7gH9</p>", html_tok), None);
    }

    #[test]
    fn a_multipart_sign_in_stays_multipart() {
        let mp = |fields: &[(&str, &str)]| -> String {
            let mut o = String::new();
            for (k, v) in fields {
                o.push_str(&format!(
                    "------B\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
                ));
            }
            o.push_str("------B--\r\n");
            o
        };
        let ct = "multipart/form-data; boundary=----B";
        let t = har(vec![
            entry(
                "POST",
                "http://localhost:9000/api/auth/token",
                &[("Content-Type", ct)],
                Some((
                    ct,
                    &mp(&[
                        ("username", "chef"),
                        ("password", "mealie-pass-1"),
                        ("remember_me", "true"),
                    ]),
                )),
                200,
                &[],
                r#"{"access_token":"eyJhbGciOiJIUzI1NiJ9.chef.sig999","token_type":"bearer"}"#,
            ),
            entry(
                "POST",
                "http://localhost:9000/api/recipes",
                &[("Authorization", "Bearer eyJhbGciOiJIUzI1NiJ9.chef.sig999")],
                Some(("application/json", r#"{"name":"Lemon pancakes"}"#)),
                201,
                &[],
                r#""lemon-pancakes""#,
            ),
            entry(
                "GET",
                "http://localhost:9000/api/recipes/lemon-pancakes",
                &[("Authorization", "Bearer eyJhbGciOiJIUzI1NiJ9.chef.sig999")],
                None,
                200,
                &[],
                r#"{"slug":"lemon-pancakes","name":"Lemon pancakes"}"#,
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.resources, 1, "{:#?}", b);
        assert!(
            b.text.contains(
                "  login POST /api/auth/token multipart username=chef password=mealie-pass-1 remember_me=true\n"
            ),
            "{}",
            b.text
        );
        assert!(b.text.contains("  token json access_token\n"), "{}", b.text);
    }

    #[test]
    fn a_write_without_a_read_is_named_and_left_out() {
        let t = har(vec![entry(
            "POST",
            "http://h:80/api/events",
            &[],
            Some(("application/json", r#"{"name":"x y"}"#)),
            202,
            &[],
            "{}",
        )]);
        let b = built(&t);
        assert_eq!(b.resources, 0);
        assert!(b.said[0].contains("no later GET"), "{:?}", b.said);
    }

    #[test]
    fn a_postman_collection_with_a_script_variable() {
        let c = r#"{
          "info": {"name": "x", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
          "variable": [{"key": "baseUrl", "value": "http://localhost:9000"}],
          "item": [
            {"name": "login", "request": {"method": "POST", "url": "{{baseUrl}}/auth",
              "body": {"mode": "raw", "raw": "{\"user\":\"a\",\"password\":\"pw\"}", "options": {"raw": {"language": "json"}}}},
             "event": [{"listen": "test", "script": {"exec": ["var j = pm.response.json();", "pm.environment.set(\"token\", j.token);"]}}]},
            {"name": "folder", "item": [
              {"name": "create", "request": {"method": "POST", "url": {"raw": "{{baseUrl}}/books"},
                "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "{{token}}"}]},
                "body": {"mode": "raw", "raw": "{\"title\":\"Dune\",\"isbn\":\"{{$guid}}\"}"}},
               "event": [{"listen": "test", "script": {"exec": ["pm.collectionVariables.set('bookId', pm.response.json().data.id)"]}}]},
              {"name": "read", "request": {"method": "GET", "url": "{{baseUrl}}/books/{{bookId}}",
                "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "{{token}}"}]}}}
            ]}
          ]}"#;
        let s = from_postman(c).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].origin, "localhost:9000");
        assert_eq!(
            s[1].produces,
            vec![("bookid".to_string(), "data.id".to_string())]
        );
        let app = app_steps(&s, "localhost:9000");
        let b = plan(&s, &app, "10.0.0.2:9000", "books", 0, 4);
        assert_eq!(b.resources, 1, "{:#?}", b);
        assert!(
            b.text
                .contains("  login POST /auth {\"user\":\"a\",\"password\":\"pw\"}"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  token json token"), "{}", b.text);
        assert!(
            b.text
                .contains("  write POST /books {\"title\":\"{v}\",\"isbn\":\"{v}\"}"),
            "{}",
            b.text
        );
        assert!(b.text.contains("  sid json data.id"), "{}", b.text);
        assert!(b.text.contains("  read /books/{sid}"), "{}", b.text);
        assert!(b.text.contains("  guess"), "{}", b.text);
    }

    #[test]
    fn postman_scripts_name_paths() {
        assert_eq!(
            postman_sets("pm.environment.set(\"id\", pm.response.json()[\"data\"][0].id);"),
            vec![("id".to_string(), "data.0.id".to_string())]
        );
        assert_eq!(
            postman_sets(
                "const r = JSON.parse(responseBody);\npm.globals.set('t', r.access_token)"
            ),
            vec![("t".to_string(), "access_token".to_string())]
        );
    }

    #[test]
    fn generate_takes_the_recording_for_its_service() {
        let m = "services:\n  - name: db\n    image: postgres:17\n    port: 5432\n    addr: 10.89.0.12\n  - name: web\n    image: example/app:1\n    port: 80\n    addr: 10.89.0.11\n    ready: \"true\"\nworkload:\n  steps: 20\n";
        let t = har(vec![
            entry(
                "GET",
                "http://localhost:8080/health",
                &[],
                None,
                200,
                &[],
                "{}",
            ),
            entry(
                "POST",
                "http://localhost:8080/api/items",
                &[],
                Some(("application/json", r#"{"name":"first item"}"#)),
                201,
                &[],
                r#"{"id":"item_7f3a9b2c4d5e6f70a1b2"}"#,
            ),
            entry(
                "GET",
                "http://localhost:8080/api/items/item_7f3a9b2c4d5e6f70a1b2",
                &[],
                None,
                200,
                &[],
                r#"{"id":"item_7f3a9b2c4d5e6f70a1b2","name":"first item"}"#,
            ),
        ]);
        let mut steps = from_har(&t).unwrap();
        link(&mut steps);
        let rec = Recording {
            label: "--from-har x.har".into(),
            steps: steps.clone(),
            service: None,
        };
        // the recording's port names no service: the app's service is the one that is no
        // database
        let g = crate::autogen::generate_with(m, Path::new("/nonexistent"), Some(&rec)).unwrap();
        assert!(
            g.plan.contains("http 10.89.0.11:80\n  service web\n"),
            "{}",
            g.plan
        );
        assert!(g.plan.contains("  write POST /api/items {\"name\":\"{v}\"}\n  sid json id\n  read /api/items/{sid}\n"), "{}", g.plan);
        let pages = g
            .files
            .iter()
            .find(|(p, _)| p == "checks/eventually_traffic_pages")
            .map(|x| x.1.clone())
            .unwrap_or_default();
        assert!(
            pages.contains("hydo-drive ready http 10.89.0.11:80 '/health'"),
            "{pages}"
        );
        assert!(
            g.manifest.contains("hydo-drive ready http 10.89.0.11:80"),
            "{}",
            g.manifest
        );
        // a --service that names no service is refused
        let bad = Recording {
            service: Some("nope".into()),
            ..rec
        };
        assert!(crate::autogen::generate_with(m, Path::new("/nonexistent"), Some(&bad)).is_err());
    }

    #[test]
    fn a_page_with_a_session_header_of_its_own_is_no_public_page() {
        let t = har(vec![
            entry("GET", "http://h:4533/app/", &[], None, 200, &[], "<html>"),
            entry(
                "POST",
                "http://h:4533/auth/login",
                &[],
                Some((
                    "application/json",
                    r#"{"username":"a","password":"pw-12345"}"#,
                )),
                200,
                &[],
                r#"{"token":"eyJhbGciOiJIUzI1NiJ9.e30.abc123"}"#,
            ),
            entry(
                "GET",
                "http://h:4533/api/transcoding",
                &[(
                    "x-nd-authorization",
                    "Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc123",
                )],
                None,
                200,
                &[],
                "[]",
            ),
        ]);
        let b = built(&t);
        assert_eq!(b.pages, vec!["/app/".to_string()]);
    }

    #[test]
    fn variables_inside_a_json_body() {
        let v = vars_in(r#"{"parentNoteId":"{tree}","n":{count},"x":{"y":"{v}"}}"#);
        assert_eq!(
            v.into_iter().collect::<Vec<_>>(),
            vec!["count".to_string(), "tree".to_string(), "v".to_string()]
        );
    }

    #[test]
    fn first_records_goes_into_the_test_block() {
        let y = with_first_records("a: 1\ntest:\n  parallel: 2\n");
        assert!(y.contains("test:\n  first_records: true"), "{y}");
        let y = with_first_records("a: 1\n");
        assert!(y.ends_with("test:\n  first_records: true   # hydo-drive init's kept names ($HYDO_OUTCOMES) stay for the run and its recovery boot\n"), "{y}");
    }
}
