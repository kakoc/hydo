//! Milestone 575 (tentative number): the request steps that a recorded session needs
//! (docs/design/traffic-workloads.md, "What the plan language says since Milestone 575"):
//!
//! ```text
//! resource r0 http app:8080
//!   firstuser POST /set-password form password1=pw&password2=pw
//!                                 a `firstuser` request may answer with a redirect (Trilium's
//!                                 302 to its sign-in page): the request is done, and the
//!                                 redirect is not followed
//!   login POST /api/auth/token multipart username=a password=pw
//!                                 a sign-in, a `firstuser` or a `setup` body after `multipart`
//!                                 is a multipart form, as a `write` body has been
//!   token json token as x-nd-authorization Bearer
//!                                 the answer's field after a scheme word, in a header of the
//!                                 plan's choice (Navidrome's `x-nd-authorization: Bearer <token>`)
//!   csrf GET /bootstrap json csrfToken
//!                                 the session's CSRF token: after each sign-in (or before it,
//!                                 when the line comes before `login`), `GET` this page and keep
//!                                 the token with the session: a field of its JSON answer (`json
//!                                 <path>`), a cookie that it sets (`cookie <name>`; the page's
//!                                 cookies go with the session), or the value of an `<input>` or
//!                                 `<meta>` tag of that name (`html <name>`). `{csrf}` sends it,
//!                                 in a header, the sign-in's request, and the body of a `write`,
//!                                 `patch` or `job` (URL-encoded in a `form` body)
//!   header X-CSRF-Token: {csrf}   a header whose value has a kept name: `{csrf}` or a `keep`
//!   header X-App-Key: {appkey}    line's name. A header whose name has no value yet is not sent
//! ```

use crate::net::{self, Answer, Net};
use crate::plan::{self, Csrf, CsrfFrom, Req, Resource};
use crate::{bits, ops};

/// Whether a text holds a kept name (`{name}`, letters, digits and `_`).
pub fn has_name(t: &str) -> bool {
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let n = after
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        if n > 0 && after[n..].starts_with('}') {
            return true;
        }
        rest = after;
    }
    false
}

/// The name of the session's CSRF token in a plan's line, and the session file's line that
/// keeps it (`{csrf}<TAB><token>`, which is no header).
pub const CSRF: &str = "{csrf}";

/// The plan's headers with the kept names put in. A header whose kept name has no value yet (a
/// `setup` request before the one that keeps it) is left out. Headers without a name are as
/// they were, and no kept name is read for them.
pub fn filled(h: &[(String, String)]) -> Vec<(String, String)> {
    filled_with(h, None)
}

/// [`filled`], with the session's CSRF token as `{csrf}`.
pub fn filled_with(h: &[(String, String)], csrf: Option<&str>) -> Vec<(String, String)> {
    if !h.iter().any(|(_, v)| has_name(v)) {
        return h.to_vec();
    }
    let vars = ops::vars();
    h.iter()
        .filter_map(|(k, v)| {
            let v = match csrf {
                Some(t) => v.replace(CSRF, t),
                None => v.clone(),
            };
            let v = plan::fill_vars(&v, &vars);
            (!has_name(&v)).then(|| (k.clone(), v))
        })
        .collect()
}

/// A session's kept lines without its CSRF token, and the token.
pub fn split_session(kept: &[(String, String)]) -> (Vec<(String, String)>, Option<String>) {
    let tok = kept
        .iter()
        .rev()
        .find(|(k, _)| k == CSRF)
        .map(|x| x.1.clone());
    (
        kept.iter().filter(|(k, _)| k != CSRF).cloned().collect(),
        tok,
    )
}

/// The CSRF token of the resource's kept session.
pub fn session_token(r: &Resource) -> Option<String> {
    let t = std::fs::read_to_string(crate::state_dir().join(format!("{}.session", r.id))).ok()?;
    t.lines().rev().find_map(|l| {
        l.split_once('\t')
            .filter(|(k, _)| *k == CSRF)
            .map(|x| x.1.to_string())
    })
}

/// A body with the session's CSRF token as `{csrf}`: URL-encoded in a form (`form` = true).
pub fn with_token(body: &[u8], tok: &str, form: bool) -> Vec<u8> {
    let tok = if form {
        tok.bytes()
            .map(|c| {
                if c.is_ascii_alphanumeric() || b"-._~".contains(&c) {
                    (c as char).to_string()
                } else {
                    format!("%{c:02X}")
                }
            })
            .collect::<String>()
    } else {
        tok.to_string()
    };
    let (pat, mut o, mut i) = (CSRF.as_bytes(), Vec::new(), 0);
    while i < body.len() {
        if body[i..].starts_with(pat) {
            o.extend_from_slice(tok.as_bytes());
            i += pat.len();
        } else {
            o.push(body[i]);
            i += 1;
        }
    }
    o
}

/// A body after `multipart` as its bytes and its content type, for any request line. Its text
/// has its names put in already; a `name=@file` part takes its bytes from `item` (src/bits.rs).
pub fn multipart(body: &str, item: &str) -> Option<(Vec<u8>, String)> {
    let parts = plan::multipart_parts(body)?;
    let b = format!("hydodrive{:016x}", bits::seed_of(item));
    let mut o = Vec::new();
    for (k, v, file) in parts {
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
    Some((o, format!("multipart/form-data; boundary={b}")))
}

/// One request of a `login`, `firstuser` or `setup` line, with its path and body filled in: a
/// multipart body goes as its bytes with its content type, any other as before.
pub fn http_line(
    addr: &str,
    q: &Req,
    h: &[(String, String)],
    path: &str,
    body: &str,
) -> Net<Answer> {
    match multipart(body, "setup") {
        Some((bytes, ct)) => {
            let mut hs: Vec<(String, String)> = h
                .iter()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("content-type"))
                .cloned()
                .collect();
            hs.push(("Content-Type".into(), ct));
            net::http_bytes(addr, &q.method, path, &hs, &bytes)
        }
        None => net::http(addr, &q.method, path, &q.headers(h), body),
    }
}

/// The value of an `<input>` or `<meta>` tag whose `name` (or `id`) is `name`: its `value` or
/// `content` attribute.
pub fn html_value(page: &str, name: &str) -> Option<String> {
    let attr = |tag: &str, a: &str| -> Option<String> {
        let low = tag.to_ascii_lowercase();
        let mut from = 0;
        while let Some(i) = low[from..].find(&format!("{a}=")) {
            let k = from + i;
            from = k + a.len() + 1;
            // a whole attribute name: `content=`, not `data-content=`
            if k > 0 && !tag.as_bytes()[k - 1].is_ascii_whitespace() {
                continue;
            }
            let rest = &tag[from..];
            let q = rest.chars().next()?;
            return Some(if q == '"' || q == '\'' {
                rest[1..].split(q).next()?.to_string()
            } else {
                rest.split(|c: char| c.is_whitespace() || c == '>' || c == '/')
                    .next()?
                    .to_string()
            });
        }
        None
    };
    let mut rest = page;
    while let Some(i) = rest.find('<') {
        let tag_end = rest[i..].find('>').map(|e| i + e + 1).unwrap_or(rest.len());
        let tag = &rest[i..tag_end];
        rest = &rest[tag_end..];
        let low = tag.to_ascii_lowercase();
        if !(low.starts_with("<input") || low.starts_with("<meta")) {
            continue;
        }
        if attr(tag, "name").as_deref() == Some(name) || attr(tag, "id").as_deref() == Some(name) {
            if let Some(v) = attr(tag, "value").or_else(|| attr(tag, "content")) {
                return Some(v);
            }
        }
    }
    None
}

/// The cookies that an answer sets, as `name=value` pairs.
fn set_cookies(a: &Answer) -> Vec<String> {
    a.all("set-cookie")
        .iter()
        .filter_map(|v| v.split(';').next().map(str::trim))
        .filter(|f| f.split_once('=').is_some_and(|(_, v)| !v.is_empty()))
        .map(str::to_string)
        .collect()
}

/// The token of a `csrf` line from its page's answer.
pub fn token_of(c: &Csrf, a: &Answer) -> Option<String> {
    match &c.from {
        CsrfFrom::Json(p) => ops::field(&a.text(), p),
        CsrfFrom::Cookie(n) => set_cookies(a).iter().find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == n).then(|| crate::pct_decode(v))
        }),
        CsrfFrom::Html(n) => html_value(&a.text(), n),
    }
    .filter(|t| !t.is_empty())
}

/// Fetches the CSRF token of the `csrf` lines before (`after` false) or after the sign-in, with
/// the headers `h`: the cookies that the pages set, which go with the session, and the last
/// token.
pub type Fetched = (Vec<String>, Option<String>);

pub fn fetch_csrf(r: &Resource, after: bool, h: &[(String, String)]) -> Result<Fetched, String> {
    let mut cookies = Vec::new();
    let mut tok = None;
    for c in r.csrf.iter().filter(|c| c.after_login == after) {
        let path = plan::fill_vars(&c.path, &ops::vars());
        let a = match net::http(&r.addr, &c.method, &path, &filled(h), "") {
            Net::Answer(a) if a.status / 100 == 2 => a,
            Net::Answer(a) => {
                return Err(format!(
                    "csrf {} {path} answered {}: {}",
                    c.method,
                    a.status,
                    a.text().chars().take(120).collect::<String>()
                ))
            }
            Net::Fail(e) | Net::Unknown(e) => return Err(format!("csrf {} {path}: {e}", c.method)),
        };
        let t = token_of(c, &a).ok_or_else(|| {
            format!(
                "csrf {} {path}: the answer has no token at {}",
                c.method,
                c.from.said()
            )
        })?;
        tok = Some(t);
        cookies.extend(set_cookies(&a));
    }
    Ok((cookies, tok))
}

/// Headers with these cookies joined to their `Cookie` header (one is added when none is). A
/// cookie whose name the header has already keeps that value: the sign-in's own is newer.
pub fn with_cookies(h: &mut Vec<(String, String)>, cookies: &[String]) {
    let have: Vec<String> = h
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .flat_map(|(_, v)| v.split(';').map(|c| c.trim().to_string()))
        .filter_map(|c| c.split_once('=').map(|x| x.0.to_string()))
        .collect();
    let cookies: Vec<&String> = cookies
        .iter()
        .filter(|c| {
            c.split_once('=')
                .is_some_and(|(n, _)| !have.iter().any(|x| x == n))
        })
        .collect();
    if cookies.is_empty() {
        return;
    }
    let add = cookies
        .iter()
        .map(|c| c.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    match h.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
        Some((_, c)) => *c = format!("{c}; {add}"),
        None => h.push(("Cookie".into(), add)),
    }
}
