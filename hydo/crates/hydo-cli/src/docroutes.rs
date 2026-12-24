//! Milestone 551 (tentative number): the write routes that a project's guide shows. A README or
//! a page under `docs/` often shows its API as `curl` commands, or as HTTP requests in code
//! blocks. Dufs's README, for example, uploads with `curl -T path-to-file
//! http://127.0.0.1:5000/new-path/path-to-file` and downloads with `curl
//! http://127.0.0.1:5000/path-to-file`. `hydo onboard --auto` takes a write of such an example,
//! with its method, path, body or uploaded file, and headers, when no OpenAPI description and no
//! route of the code scan gives a write route ([`plan_of`]). Nothing here knows an app: the rules
//! read curl's options and the HTTP request's lines only.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// The body of an example's request.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    None,
    /// `-d`, `--data`, `--data-raw`, `--json`, or the body of an HTTP request: the text.
    Text(String),
    /// `-T <file>`, or `-d @<file>` and `--data-binary @<file>`: a file's bytes.
    File,
    /// `-F name=value` and `-F name=@file`: (name, value or file name, whether a file).
    Form(Vec<(String, String, bool)>),
}

/// One request that the guide shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub method: String,
    /// The path, without the query and the fragment.
    pub path: String,
    pub body: Body,
    pub headers: Vec<(String, String)>,
    /// curl's `-u user:password`.
    pub user: Option<String>,
    /// `curl command` or `HTTP request`.
    pub kind: &'static str,
    /// `<file>:<line>`, relative to the repository.
    pub at: String,
}

/// The guide's files: `README*` at the top, and the Markdown, reStructuredText, AsciiDoc and text
/// files under `docs/`, `doc/` and `documentation/`, three levels deep, at most 400.
pub fn guide_files(top: &Path) -> Vec<PathBuf> {
    let text_ext = |p: &Path| {
        p.extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| matches!(x, "md" | "mdx" | "rst" | "adoc" | "txt"))
    };
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(top) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for p in v {
            let n = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if n.starts_with("readme") && p.is_file() && (text_ext(&p) || !n.contains('.')) {
                files.push(p);
            }
        }
    }
    for d in ["docs", "doc", "documentation"] {
        let mut stack = vec![(top.join(d), 0usize)];
        while let Some((d, depth)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            v.sort();
            for p in v.into_iter().rev() {
                if p.is_dir() && depth < 3 {
                    stack.push((p, depth + 1));
                } else if text_ext(&p) && files.len() < 400 {
                    files.push(p);
                }
            }
        }
    }
    files
}

/// The words of a shell command line: quotes and backslashes as a shell reads them, a `#` at a
/// word's start ends the line, and an operator (`|`, `;`, `&`, `>`, `<`) is `None`, which ends a
/// command.
fn shell_words(s: &str) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            ' ' | '\t' => {
                if in_word {
                    out.push(Some(std::mem::take(&mut cur)));
                    in_word = false;
                }
            }
            '#' if !in_word => break,
            '|' | ';' | '&' | '>' | '<' => {
                if in_word {
                    out.push(Some(std::mem::take(&mut cur)));
                    in_word = false;
                }
                out.push(None);
            }
            '\'' => {
                in_word = true;
                for q in it.by_ref() {
                    if q == '\'' {
                        break;
                    }
                    cur.push(q);
                }
            }
            '"' => {
                in_word = true;
                while let Some(q) = it.next() {
                    match q {
                        '"' => break,
                        '\\' => match it.peek() {
                            Some(&n) if matches!(n, '"' | '\\' | '$' | '`') => {
                                cur.push(n);
                                it.next();
                            }
                            _ => cur.push('\\'),
                        },
                        _ => cur.push(q),
                    }
                }
            }
            '\\' => {
                in_word = true;
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            _ => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(Some(cur));
    }
    out
}

/// curl's options that take a value (the long names, and the letters of the short ones).
const CURL_VALUE_LONG: &[&str] = &[
    "request",
    "data",
    "data-raw",
    "data-binary",
    "data-ascii",
    "data-urlencode",
    "json",
    "form",
    "form-string",
    "upload-file",
    "header",
    "user",
    "output",
    "cookie",
    "cookie-jar",
    "referer",
    "user-agent",
    "max-time",
    "connect-timeout",
    "write-out",
    "url",
    "config",
    "cert",
    "cacert",
    "capath",
    "key",
    "pass",
    "proxy",
    "proxy-user",
    "range",
    "continue-at",
    "retry",
    "retry-delay",
    "retry-max-time",
    "resolve",
    "connect-to",
    "unix-socket",
    "dump-header",
    "time-cond",
    "oauth2-bearer",
    "limit-rate",
    "max-filesize",
    "interface",
    "aws-sigv4",
    "netrc-file",
    "output-dir",
    "variable",
    "expand-url",
];
const CURL_VALUE_SHORT: &str = "XdFTHuobcAeEKmwxrCDUzYytQ";

/// The parts of one curl command (the words after `curl`).
#[derive(Default)]
struct Curl {
    method: Option<String>,
    url: Option<String>,
    data: Vec<String>,
    file_data: bool,
    form: Vec<(String, String, bool)>,
    upload: bool,
    headers: Vec<(String, String)>,
    user: Option<String>,
    get: bool,
    head: bool,
}

/// One option of curl with its value.
fn put(c: &mut Curl, opt: &str, v: String) {
    match opt {
        "X" | "request" => c.method = Some(v.to_ascii_uppercase()),
        "d" | "data" | "data-raw" | "data-ascii" | "data-urlencode" | "data-binary" | "json" => {
            if v.starts_with('@') && opt != "data-raw" {
                c.file_data = true;
            } else {
                c.data.push(v);
            }
        }
        "F" | "form" | "form-string" => {
            if let Some((k, val)) = v.split_once('=') {
                let file = val.starts_with('@') || val.starts_with('<');
                let val = val
                    .trim_start_matches(['@', '<'])
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .to_string();
                c.form
                    .push((k.to_string(), val, file && opt != "form-string"));
            }
        }
        "T" | "upload-file" => c.upload = true,
        "H" | "header" => {
            if let Some((k, val)) = v.split_once(':') {
                c.headers
                    .push((k.trim().to_string(), val.trim().to_string()));
            }
        }
        "u" | "user" => c.user = Some(v),
        "oauth2-bearer" => c
            .headers
            .push(("Authorization".into(), format!("Bearer {v}"))),
        "url" => {
            if c.url.is_none() {
                c.url = Some(v)
            }
        }
        _ => {}
    }
}

fn curl_of(args: &[String]) -> Curl {
    let mut c = Curl::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if let Some(long) = a.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            match name {
                "get" => c.get = true,
                "head" => c.head = true,
                _ if CURL_VALUE_LONG.contains(&name) => {
                    let v = match inline {
                        Some(v) => v,
                        None => {
                            i += 1;
                            args.get(i - 1).cloned().unwrap_or_default()
                        }
                    };
                    put(&mut c, name, v);
                }
                _ => {}
            }
        } else if a.len() > 1 && a.starts_with('-') {
            let chars: Vec<char> = a[1..].chars().collect();
            for (k, ch) in chars.iter().enumerate() {
                match ch {
                    'G' => c.get = true,
                    'I' => c.head = true,
                    _ if CURL_VALUE_SHORT.contains(*ch) => {
                        let rest: String = chars[k + 1..].iter().collect();
                        let v = if rest.is_empty() {
                            i += 1;
                            args.get(i - 1).cloned().unwrap_or_default()
                        } else {
                            rest
                        };
                        put(&mut c, &ch.to_string(), v);
                        break;
                    }
                    _ => {}
                }
            }
        } else if c.url.is_none() {
            c.url = Some(a.clone());
        }
    }
    c
}

/// A URL's host (with its port) and its path without the query; a URL that starts at its path
/// has an empty host.
fn split_url(u: &str) -> Option<(String, String)> {
    let rest = match u.find("://") {
        Some(k) => &u[k + 3..],
        None => u,
    };
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return None;
    }
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..cut].to_string();
    let tail = &rest[cut..];
    let path = tail.split(['?', '#']).next().unwrap_or("");
    let path = if path.is_empty() { "/" } else { path };
    path.starts_with('/').then(|| (host, path.to_string()))
}

/// Words that a placeholder in a guide holds (`your-token`, `<token>`, `$TOKEN`).
fn placeholder(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    v.contains(['<', '>', '$', '{', '}', '[', ']', '…'])
        || v.contains("...")
        || l.is_empty()
        || [
            "your",
            "xxx",
            "here",
            "changeme",
            "example",
            "placeholder",
            "redacted",
            "my-token",
            "mytoken",
            "secret",
        ]
        .iter()
        .any(|w| l.contains(w))
}

/// Whether a URL's host is the app that the guide documents, not another site: a loopback
/// name, a placeholder (`<host>`, `$URL`, `your-domain.com`, `example.com`), a service of the
/// Compose file, or the app's port.
fn the_apps_host(host: &str, port: Option<u16>, names: &[String]) -> bool {
    let h = host.rsplit('@').next().unwrap_or(host).to_ascii_lowercase();
    let (name, p) = match h.rsplit_once(':') {
        Some((n, p)) if !n.ends_with(':') && p.chars().all(|c| c.is_ascii_digit()) => {
            (n.to_string(), p.parse::<u16>().ok())
        }
        _ => (h.clone(), None),
    };
    let name = name.trim_matches(['[', ']']).to_string();
    if name.is_empty() || placeholder(&name) {
        return true;
    }
    if matches!(
        name.as_str(),
        "localhost" | "127.0.0.1" | "0.0.0.0" | "::1" | "host.docker.internal"
    ) {
        return true;
    }
    if name.split(['.', '-', '_']).any(|w| {
        matches!(
            w,
            "domain"
                | "yourdomain"
                | "mydomain"
                | "server"
                | "host"
                | "hostname"
                | "instance"
                | "myapp"
        )
    }) {
        return true;
    }
    if names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        return true;
    }
    p.is_some() && p == port
}

/// The example of one curl command's words, when it is a request to the app.
fn curl_example(
    args: &[String],
    at: String,
    port: Option<u16>,
    names: &[String],
) -> Option<Example> {
    let c = curl_of(args);
    let (host, path) = split_url(c.url.as_deref()?)?;
    if !the_apps_host(&host, port, names) {
        return None;
    }
    let method = match &c.method {
        Some(m) => m.clone(),
        None if c.upload => "PUT".into(),
        None if c.get => "GET".into(),
        None if !c.data.is_empty() || c.file_data || !c.form.is_empty() => "POST".into(),
        None if c.head => "HEAD".into(),
        None => "GET".into(),
    };
    let body = if c.upload || (c.file_data && c.data.is_empty()) {
        Body::File
    } else if !c.form.is_empty() {
        Body::Form(c.form)
    } else if !c.data.is_empty() && !c.get {
        Body::Text(c.data.join("&"))
    } else {
        Body::None
    };
    Some(Example {
        method,
        path,
        body,
        headers: c.headers,
        user: c.user,
        kind: "curl command",
        at,
    })
}

/// The requests that one file of the guide shows: each `curl` command (in a code block, or on a
/// line of its own, also after a prompt `$ `), with its continued lines, and each HTTP request
/// in a code block (`POST /api/items HTTP/1.1`, its headers, an empty line and its body).
pub fn examples_in(text: &str, file: &str, port: Option<u16>, names: &[String]) -> Vec<Example> {
    let request_line =
        regex::Regex::new(r"^(GET|POST|PUT|PATCH|DELETE)\s+(\S+)(\s+HTTP/[0-9.]+)?\s*$")
            .expect("a valid pattern");
    let header_line = regex::Regex::new(r"^([A-Za-z0-9-]+):\s*(.*)$").expect("a valid pattern");
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    let mut k = 0;
    while k < lines.len() {
        let raw = lines[k];
        let t = raw.trim();
        let at = format!("{file}:{}", k + 1);
        if t.starts_with("```") || t.starts_with("~~~") {
            let mark = &t[..3];
            fence = match fence {
                Some(m) if m == mark => None,
                Some(m) => Some(m),
                None => Some(mark.to_string()),
            };
            k += 1;
            continue;
        }
        // a command with its continued lines
        let mut cmd = t.to_string();
        let first = k;
        while cmd.ends_with('\\') && k + 1 < lines.len() {
            cmd.pop();
            k += 1;
            cmd.push(' ');
            cmd.push_str(lines[k].trim());
        }
        k += 1;
        let cmd = cmd
            .trim_start_matches(['$', '>', '%'])
            .trim()
            .trim_matches('`')
            .to_string();
        if cmd.contains("curl") && (fence.is_some() || cmd.starts_with("curl ")) {
            let words = shell_words(&cmd);
            for part in words.split(|w| w.is_none()) {
                let part: Vec<String> = part.iter().flatten().cloned().collect();
                if part.first().map(String::as_str) == Some("curl") {
                    if let Some(e) = curl_example(&part[1..], at.clone(), port, names) {
                        out.push(e);
                    }
                }
            }
            continue;
        }
        if fence.is_none() || k - 1 != first {
            continue;
        }
        let Some(c) = request_line.captures(&cmd) else {
            continue;
        };
        let Some((host, path)) = split_url(&c[2]) else {
            continue;
        };
        if !host.is_empty() && !the_apps_host(&host, port, names) {
            continue;
        }
        let mut headers = Vec::new();
        let mut body = String::new();
        let mut in_body = false;
        while k < lines.len() {
            let l = lines[k].trim_end();
            let lt = l.trim();
            if lt.starts_with("```") || lt.starts_with("~~~") || request_line.is_match(lt) {
                break;
            }
            if lt.starts_with("HTTP/") {
                break;
            }
            if !in_body {
                if lt.is_empty() {
                    in_body = true;
                } else if let Some(h) = header_line.captures(lt) {
                    headers.push((h[1].to_string(), h[2].trim().to_string()));
                } else {
                    break;
                }
            } else {
                body.push_str(lt);
                body.push('\n');
            }
            k += 1;
        }
        let body = body.trim();
        out.push(Example {
            method: c[1].to_string(),
            path,
            body: if body.is_empty() {
                Body::None
            } else {
                Body::Text(body.to_string())
            },
            headers,
            user: None,
            kind: "HTTP request",
            at,
        });
    }
    out
}

/// Every request of the guide's files ([`guide_files`]) that goes to the app.
pub fn examples(top: &Path, port: Option<u16>, names: &[String]) -> Vec<Example> {
    let mut out = Vec::new();
    for f in guide_files(top) {
        if std::fs::metadata(&f).map(|m| m.len()).unwrap_or(u64::MAX) > 512_000 {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let rel = f.strip_prefix(top).unwrap_or(&f).display().to_string();
        out.extend(examples_in(&text, &rel, port, names));
    }
    out
}

/// The keys of a body that hold an item's text: the first of these takes the item's value.
const TEXT_KEYS: &[&str] = &[
    "name",
    "title",
    "text",
    "content",
    "description",
    "value",
    "message",
    "note",
    "body",
    "label",
    "summary",
    "comment",
    "subject",
    "url",
    "link",
];

/// Keys whose value is no free text: an id, an address, a secret or a choice.
const NOT_TEXT_KEYS: &[&str] = &[
    "id", "uuid", "email", "password", "type", "kind", "status", "role", "lang", "locale", "color",
    "colour", "date", "time", "token", "key", "format", "mode", "currency", "state",
];

/// The item's value for a field of text: in a link field whose example is a link, a link that ends
/// with it (`https://example.org/{v}`), which an API that checks links takes.
fn text_value(key: &str, example: &Value) -> String {
    let k = key.to_ascii_lowercase();
    match example.as_str() {
        Some(e) if matches!(k.as_str(), "url" | "link" | "href") && e.starts_with("http") => {
            format!("{}/{{v}}", e.trim_end_matches('/'))
        }
        _ => "{v}".into(),
    }
}

/// The JSON body with the item's value `{v}` in the field that holds its text, else in its first
/// text field; None when it has no text field.
fn fill_json(v: &mut Value, depth: usize) -> bool {
    match v {
        Value::Array(a) => a.first_mut().is_some_and(|x| fill_json(x, depth)),
        Value::Object(m) => {
            for k in TEXT_KEYS {
                let key = m
                    .keys()
                    .find(|x| x.to_ascii_lowercase() == *k && m[x.as_str()].is_string())
                    .cloned();
                if let Some(key) = key {
                    let v = text_value(&key, &m[key.as_str()]);
                    m.insert(key, Value::String(v));
                    return true;
                }
            }
            let key = m
                .iter()
                .find(|(k, x)| {
                    x.is_string() && !NOT_TEXT_KEYS.contains(&k.to_ascii_lowercase().as_str())
                })
                .map(|(k, _)| k.clone());
            if let Some(key) = key {
                let v = text_value(&key, &m[key.as_str()]);
                m.insert(key, Value::String(v));
                return true;
            }
            depth < 2 && m.values_mut().any(|x| fill_json(x, depth + 1))
        }
        _ => false,
    }
}

/// The plan's body of an example's write, with the item's value in it: (the text after the
/// path, whether the guide's own body gave it). None when no field can hold the value.
fn plan_body(b: &Body, method: &str) -> Option<(String, bool)> {
    match b {
        Body::File => Some(("{\"item\":\"{v}\"}".into(), true)),
        Body::None if method == "PUT" => Some(("{\"item\":\"{v}\"}".into(), false)),
        Body::None => None,
        Body::Text(t) => {
            let t = t.trim();
            if t.starts_with('{') || t.starts_with('[') {
                let mut v: Value = serde_json::from_str(t).ok()?;
                fill_json(&mut v, 0).then(|| (v.to_string(), true))
            } else if t.contains('=') && !t.contains(char::is_whitespace) {
                let mut parts: Vec<(String, String)> = t
                    .split('&')
                    .filter_map(|p| p.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                let at = parts
                    .iter()
                    .position(|(k, _)| TEXT_KEYS.contains(&k.to_ascii_lowercase().as_str()))
                    .or_else(|| {
                        parts.iter().position(|(k, _)| {
                            !NOT_TEXT_KEYS.contains(&k.to_ascii_lowercase().as_str())
                        })
                    })?;
                parts[at].1 = "{v}".into();
                let f: Vec<String> = parts.iter().map(|(k, v)| format!("{k}={v}")).collect();
                Some((format!("form {}", f.join("&")), true))
            } else {
                None
            }
        }
        Body::Form(parts) => {
            let texts: Vec<usize> = (0..parts.len()).filter(|i| !parts[*i].2).collect();
            let at = texts
                .iter()
                .copied()
                .find(|i| TEXT_KEYS.contains(&parts[*i].0.to_ascii_lowercase().as_str()))
                .or_else(|| texts.first().copied());
            let mut f = Vec::new();
            for (i, (k, v, file)) in parts.iter().enumerate() {
                if *file {
                    let ext = Path::new(v)
                        .extension()
                        .and_then(|x| x.to_str())
                        .filter(|x| !x.is_empty() && x.len() <= 5)
                        .unwrap_or("txt");
                    f.push(format!("{k}=@{{id}}.{ext}"));
                } else if Some(i) == at {
                    f.push(format!("{k}={{v}}"));
                } else {
                    f.push(format!("{k}={v}"));
                }
            }
            (!f.is_empty()).then(|| (format!("multipart {}", f.join(" ")), true))
        }
    }
}

/// A path's part that names one item: a parameter (`{id}`, `:id`, `<id>`), a number, or a long
/// hexadecimal or UUID text.
fn item_part(p: &str) -> bool {
    (p.starts_with('{') && p.ends_with('}'))
        || p.starts_with(':')
        || (p.starts_with('<') && p.ends_with('>'))
        || (!p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        || (p.len() >= 8 && p.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

/// The answer's field that names the item, from the guide's parameter (`{uuid}` gives `uuid`).
fn id_field(p: &str) -> String {
    let n = p
        .trim_matches(['{', '}', '<', '>', ':'])
        .to_ascii_lowercase();
    if matches!(n.as_str(), "id" | "uuid" | "uid" | "key" | "slug") {
        n
    } else {
        "id".into()
    }
}

/// The words of a path (`/api/v1/upload-file` gives `api`, `v1`, `upload`, `file`).
fn path_words(p: &str) -> Vec<String> {
    p.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect()
}

/// The headers and the sign-in of an example's write: (the plan's `header` lines, whether a
/// sign-in that the guide only names by a placeholder is needed).
fn auth_lines(e: &Example) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut needs = false;
    for (k, v) in &e.headers {
        let lk = k.to_ascii_lowercase();
        if matches!(
            lk.as_str(),
            "content-length" | "host" | "accept" | "content-type" | "destination"
        ) && !(lk == "content-type" && e.body == Body::File)
        {
            continue;
        }
        let auth = lk == "authorization"
            || lk == "cookie"
            || ["token", "key", "auth", "secret"]
                .iter()
                .any(|w| lk.contains(w));
        if placeholder(v) || v.is_empty() {
            needs |= auth;
            continue;
        }
        lines.push(format!("  header {k}: {v}"));
    }
    if let Some(u) = &e.user {
        let (user, pw) = u.split_once(':').unwrap_or((u, ""));
        let generic = |x: &str| {
            matches!(
                x.to_ascii_lowercase().as_str(),
                "user"
                    | "username"
                    | "name"
                    | "login"
                    | "me"
                    | "pass"
                    | "password"
                    | "passwd"
                    | "pwd"
                    | "secret"
            )
        };
        if pw.is_empty() || placeholder(user) || placeholder(pw) || generic(user) || generic(pw) {
            needs = true;
        } else {
            lines.push(format!(
                "  header Authorization: Basic {}",
                crate::htmlreport::base64(u.as_bytes())
            ));
        }
    }
    (lines, needs)
}

/// The plan lines of a write that the guide shows, with a read of it, when the API has no other
/// description of its writes: (lines, why, whether a sign-in that the plan lacks may refuse it).
///
/// The writes are the `POST` and `PUT` requests whose path says nothing of an account or of
/// removing something. A `PUT` names its item by the client's id when it uploads a file, when its
/// last part names one item, or when the guide reads a path of the same last part: the plan's
/// path ends with `{id}` (and the example's extension), and the read is a `GET` of that path.
/// A `POST` of a collection is read at `<collection>/{sid}` when the guide reads one item there,
/// else at the collection when the guide lists it, else at a guessed `<collection>/{sid}`. The
/// body is the guide's, with the item's value in its field of text. A header that the example
/// sends goes with every request, unless it is a placeholder: then the write needs a sign-in.
pub fn plan_of(
    top: &Path,
    port: Option<u16>,
    names: &[String],
) -> Option<(Vec<String>, String, bool)> {
    choose(&examples(top, port, names))
}

/// [`plan_of`] over the examples.
pub fn choose(ex: &[Example]) -> Option<(Vec<String>, String, bool)> {
    let reads: Vec<&Example> = ex.iter().filter(|e| e.method == "GET").collect();
    let mut best: Option<(i32, Vec<String>, String, bool)> = None;
    for w in ex
        .iter()
        .filter(|e| e.method == "POST" || e.method == "PUT")
    {
        let words = path_words(&w.path);
        if words.iter().any(|x| {
            crate::autogen::ACCOUNT_WORDS.contains(&x.as_str())
                || crate::autogen::REMOVE_WORDS.contains(&x.as_str())
        }) {
            continue;
        }
        let Some((body, own_body)) = plan_body(&w.body, &w.method) else {
            continue;
        };
        let path = w.path.trim_end_matches('/');
        let path = if path.is_empty() { "/" } else { path };
        let parts: Vec<&str> = path.split('/').collect();
        let last = *parts.last().unwrap_or(&"");
        let mut score = 0;
        let mut guess = !own_body;
        let (write_path, sid, read, why_read) = if w.method == "PUT" {
            let same_last = reads.iter().find(|r| {
                let rl = r
                    .path
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or("");
                !last.is_empty() && rl == last
            });
            if !(w.body == Body::File || item_part(last) || same_last.is_some()) || last.is_empty()
            {
                continue;
            }
            let ext = Path::new(last)
                .extension()
                .and_then(|x| x.to_str())
                .filter(|x| {
                    !x.is_empty() && x.len() <= 5 && x.chars().all(|c| c.is_ascii_alphanumeric())
                })
                .map(|x| format!(".{x}"))
                .unwrap_or_default();
            let parent = parts[..parts.len() - 1].join("/");
            let p = format!("{parent}/{{id}}{ext}");
            if same_last.is_some() {
                score += 10;
            }
            let why = match same_last {
                Some(r) => format!(
                    "read back with a GET of the same path, as the guide reads its {} ({})",
                    r.path, r.at
                ),
                None => "read back with a GET of the same path".to_string(),
            };
            (p.clone(), "client".to_string(), p, why)
        } else {
            let one = reads.iter().find(|r| {
                let rp = r.path.trim_end_matches('/');
                rp.strip_prefix(path)
                    .and_then(|x| x.strip_prefix('/'))
                    .is_some_and(|x| !x.contains('/') && item_part(x))
            });
            let list = reads.iter().find(|r| r.path.trim_end_matches('/') == path);
            score += 1;
            match (one, list) {
                (Some(r), _) => {
                    score += 10;
                    let x = r
                        .path
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or("");
                    (
                        w.path.clone(),
                        format!("json {}", id_field(x)),
                        format!("{path}/{{sid}}"),
                        format!("read back at {path}/{{id}}, as the guide reads one item with GET {} ({})", r.path, r.at),
                    )
                }
                (None, Some(r)) => {
                    score += 8;
                    (
                        w.path.clone(),
                        "client".to_string(),
                        path.to_string(),
                        format!(
                            "found in the list that the guide reads with GET {} ({})",
                            r.path, r.at
                        ),
                    )
                }
                (None, None) => {
                    guess = true;
                    (
                        w.path.clone(),
                        "json id".to_string(),
                        format!("{path}/{{sid}}"),
                        format!("with a guessed read at {path}/{{id}}"),
                    )
                }
            }
        };
        if own_body {
            score += 3;
        }
        if words
            .iter()
            .any(|x| crate::autogen::CREATE_WORDS.contains(&x.as_str()))
        {
            score += 2;
        }
        if guess {
            score -= 10;
        }
        let (mut lines, needs) = auth_lines(w);
        lines.push(format!("  write {} {write_path} {body}", w.method));
        lines.push(format!("  sid {sid}"));
        lines.push(format!("  read {read}"));
        let file_only = matches!(&w.body, Body::Form(p) if p.iter().all(|x| x.2));
        lines.push(if file_only {
            "  expect file".to_string()
        } else {
            "  expect {v}".to_string()
        });
        if guess {
            lines.push("  guess".into());
        }
        let why = format!(
            "the write {} {} that the guide shows as a {} ({}), {why_read}",
            w.method, w.path, w.kind, w.at
        );
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, lines, why, needs));
        }
    }
    best.map(|(_, l, w, n)| (l, w, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec!["files".into(), "10.89.0.11".into()]
    }

    /// A file server's README, as Dufs v0.48.0 shows its API: an upload with `curl -T`, a
    /// download, and commands that are no write (a delete, a move, a folder) or go to another
    /// site.
    const FILES_README: &str = "# files\n\n## API\n\nUpload a file\n\n```sh\ncurl -T path-to-file http://127.0.0.1:5000/new-path/path-to-file\n```\n\nDownload a file\n```sh\ncurl http://127.0.0.1:5000/path-to-file           # download the file\ncurl http://127.0.0.1:5000/path-to-file?hash      # its sha256\n```\n\n```sh\ncurl -X DELETE http://127.0.0.1:5000/path-to-file-or-folder\ncurl -X MKCOL http://127.0.0.1:5000/path-to-folder\ncurl -X MOVE http://127.0.0.1:5000/path -H \"Destination: http://127.0.0.1:5000/new-path\"\ncurl http://127.0.0.1:5000/file --user user:pass                 # basic auth\n```\n\n```sh\nupload_offset=$(curl -I -s http://127.0.0.1:5000/file | tr -d '\\r' | sed -n 's/content-length: //p')\ndd skip=$upload_offset if=file status=none ibs=1 | \\\n  curl -X PATCH -H \"X-Update-Range: append\" --data-binary @- http://127.0.0.1:5000/file\n```\n\nInstall: `curl -fsSL https://get.example-installer.io/install.sh | sh` is not ours:\n\n```sh\ncurl -fsSL https://raw.githubusercontent.com/o/r/main/install.sh | sh\n```\n";

    #[test]
    fn an_upload_with_curl_and_its_download() {
        let ex = examples_in(FILES_README, "README.md", Some(5000), &names());
        let m: Vec<(&str, &str)> = ex
            .iter()
            .map(|e| (e.method.as_str(), e.path.as_str()))
            .collect();
        assert_eq!(
            m,
            [
                ("PUT", "/new-path/path-to-file"),
                ("GET", "/path-to-file"),
                ("GET", "/path-to-file"),
                ("DELETE", "/path-to-file-or-folder"),
                ("MKCOL", "/path-to-folder"),
                ("MOVE", "/path"),
                ("GET", "/file"),
                ("PATCH", "/file"),
            ]
        );
        assert_eq!(ex[0].body, Body::File);
        assert_eq!(ex[0].at, "README.md:8");
        assert_eq!(ex[6].user.as_deref(), Some("user:pass"));
        let (lines, why, needs) = choose(&ex).unwrap();
        assert_eq!(
            lines,
            [
                "  write PUT /new-path/{id} {\"item\":\"{v}\"}",
                "  sid client",
                "  read /new-path/{id}",
                "  expect {v}",
            ]
        );
        assert!(!needs);
        assert_eq!(
            why,
            "the write PUT /new-path/path-to-file that the guide shows as a curl command (README.md:8), read back with a GET of the same path, as the guide reads its /path-to-file (README.md:13)"
        );
    }

    #[test]
    fn a_post_with_a_json_body_and_a_read_of_one_item() {
        let doc = "Create a note:\n\n```bash\ncurl -X POST http://localhost:8080/api/notes \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer <your-token>' \\\n  -d '{\"title\": \"Groceries\", \"content\": \"milk\", \"pinned\": false}'\n```\n\nRead it:\n\n```\n$ curl http://localhost:8080/api/notes/42\n```\n";
        let ex = examples_in(doc, "docs/api.md", Some(8080), &[]);
        assert_eq!(ex.len(), 2);
        let (lines, why, needs) = choose(&ex).unwrap();
        assert_eq!(
            lines,
            [
                "  write POST /api/notes {\"title\":\"{v}\",\"content\":\"milk\",\"pinned\":false}",
                "  sid json id",
                "  read /api/notes/{sid}",
                "  expect {v}",
            ]
        );
        // the token is a placeholder: the write needs a sign-in that the plan lacks
        assert!(needs);
        assert!(why.contains("docs/api.md:4"), "{why}");
        assert!(why.contains("GET /api/notes/42 (docs/api.md:13)"), "{why}");
    }

    #[test]
    fn an_http_request_in_a_code_block() {
        let doc = "```http\nPOST /api/v1/bookmarks HTTP/1.1\nHost: localhost:3000\nX-Api-Key: k0123456789\nContent-Type: application/json\n\n{\"url\": \"https://example.org\", \"tags\": [\"a\"]}\n```\n\n```http\nGET /api/v1/bookmarks HTTP/1.1\n```\n";
        let ex = examples_in(doc, "README.md", Some(3000), &[]);
        assert_eq!(ex.len(), 2);
        assert_eq!(
            ex[0].headers[1],
            ("X-Api-Key".to_string(), "k0123456789".to_string())
        );
        let (lines, _, needs) = choose(&ex).unwrap();
        assert_eq!(
            lines,
            [
                "  header X-Api-Key: k0123456789",
                "  write POST /api/v1/bookmarks {\"url\":\"https://example.org/{v}\",\"tags\":[\"a\"]}",
                "  sid client",
                "  read /api/v1/bookmarks",
                "  expect {v}",
            ]
        );
        assert!(!needs);
    }

    #[test]
    fn a_form_upload_and_a_basic_sign_in() {
        let doc = "```\ncurl -u admin:s3cr3tpw -F 'title=Holiday' -F 'file=@photo.jpg' http://app:9000/upload\ncurl -u admin:s3cr3tpw http://app:9000/upload/7\n```\n";
        let ex = examples_in(doc, "README", None, &["app".to_string()]);
        let (lines, _, needs) = choose(&ex).unwrap();
        assert_eq!(
            lines,
            [
                format!(
                    "  header Authorization: Basic {}",
                    crate::htmlreport::base64(b"admin:s3cr3tpw")
                )
                .as_str(),
                "  write POST /upload multipart title={v} file=@{id}.jpg",
                "  sid json id",
                "  read /upload/{sid}",
                "  expect {v}",
            ]
        );
        assert!(!needs);
    }

    #[test]
    fn no_write_of_an_account_another_site_or_without_a_value() {
        let doc = "```\ncurl -X POST http://localhost:3000/api/auth/login -d '{\"username\":\"a\",\"password\":\"b\"}'\ncurl -X POST https://api.github.com/repos/o/r/issues -d '{\"title\":\"x\"}'\ncurl -X POST http://localhost:3000/api/items/42/delete\ncurl -X POST http://localhost:3000/api/rebuild\ncurl -X PUT http://localhost:3000/api/settings -d '{\"theme\":\"dark\"}'\n```\n";
        let ex = examples_in(doc, "README.md", Some(3000), &[]);
        assert_eq!(ex.len(), 4, "{ex:?}");
        assert!(choose(&ex).is_none());
    }

    #[test]
    fn words_of_a_shell_line() {
        assert_eq!(
            shell_words("curl -H \"A: b\\\"c\" 'x y' z # note | no"),
            [
                Some("curl".to_string()),
                Some("-H".into()),
                Some("A: b\"c".into()),
                Some("x y".into()),
                Some("z".into())
            ]
        );
        assert_eq!(
            shell_words("a | curl b"),
            [
                Some("a".to_string()),
                None,
                Some("curl".into()),
                Some("b".into())
            ]
        );
        assert!(the_apps_host("127.0.0.1:5000", None, &[]));
        assert!(the_apps_host("<your-server>", None, &[]));
        assert!(the_apps_host("$HOST", None, &[]));
        assert!(the_apps_host("files.your-domain.com", None, &[]));
        assert!(!the_apps_host("api.github.com", None, &[]));
        assert!(the_apps_host("10.0.0.5:5000", Some(5000), &[]));
        assert_eq!(
            split_url("http://127.0.0.1:5000?json"),
            Some(("127.0.0.1:5000".into(), "/".into()))
        );
    }
}
