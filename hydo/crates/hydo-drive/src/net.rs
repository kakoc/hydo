//! The two wire protocols: Redis's RESP and HTTP/1.1 without TLS. Each request opens its own
//! connection, so a killed or restarted server never leaves a half-read stream behind.
//!
//! The outcome of a request follows one rule for both:
//! - no connection: the request never left, so it certainly had no effect (`Fail`);
//! - an answer: `Answer`, judged by the caller;
//! - a connection without a whole answer (a reset, a timeout): the server may have applied it
//!   (`Unknown`).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Net<T> {
    Answer(T),
    Fail(String),
    Unknown(String),
}

pub fn timeout() -> Duration {
    let ms = std::env::var("HYDO_DRIVE_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    Duration::from_millis(ms)
}

fn connect(addr: &str) -> Result<TcpStream, String> {
    let t = timeout();
    let a = addr
        .to_socket_addrs()
        .map_err(|e| format!("{addr}: {e}"))?
        .next()
        .ok_or(format!("{addr}: no address"))?;
    let s = TcpStream::connect_timeout(&a, t).map_err(|e| format!("{addr}: {e}"))?;
    let _ = s.set_read_timeout(Some(t));
    let _ = s.set_write_timeout(Some(t));
    let _ = s.set_nodelay(true);
    Ok(s)
}

// ---------------------------------------------------------------- RESP

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resp {
    Simple(String),
    Error(String),
    Int(i64),
    Bulk(Option<Vec<u8>>),
    Array(Option<Vec<Resp>>),
}

pub fn resp_encode(args: &[&[u8]]) -> Vec<u8> {
    let mut o = format!("*{}\r\n", args.len()).into_bytes();
    for a in args {
        o.extend_from_slice(format!("${}\r\n", a.len()).as_bytes());
        o.extend_from_slice(a);
        o.extend_from_slice(b"\r\n");
    }
    o
}

struct Reader<R: Read> {
    r: R,
    buf: Vec<u8>,
    pos: usize,
}

impl<R: Read> Reader<R> {
    fn fill(&mut self) -> std::io::Result<()> {
        let mut b = [0u8; 4096];
        let n = self.r.read(&mut b)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "the connection closed",
            ));
        }
        self.buf.extend_from_slice(&b[..n]);
        Ok(())
    }
    fn line(&mut self) -> std::io::Result<Vec<u8>> {
        loop {
            if let Some(k) = self.buf[self.pos..].windows(2).position(|w| w == b"\r\n") {
                let l = self.buf[self.pos..self.pos + k].to_vec();
                self.pos += k + 2;
                return Ok(l);
            }
            self.fill()?;
        }
    }
    fn take(&mut self, n: usize) -> std::io::Result<Vec<u8>> {
        while self.buf.len() - self.pos < n {
            self.fill()?;
        }
        let v = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(v)
    }
    fn resp(&mut self) -> std::io::Result<Resp> {
        let l = self.line()?;
        let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "not a RESP answer");
        let (t, rest) = l.split_first().ok_or_else(bad)?;
        let text = String::from_utf8_lossy(rest).to_string();
        let num = |s: &str| s.parse::<i64>().map_err(|_| bad());
        Ok(match t {
            b'+' => Resp::Simple(text),
            b'-' => Resp::Error(text),
            b':' => Resp::Int(num(&text)?),
            b'$' => {
                let n = num(&text)?;
                if n < 0 {
                    Resp::Bulk(None)
                } else {
                    let v = self.take(n as usize + 2)?;
                    Resp::Bulk(Some(v[..n as usize].to_vec()))
                }
            }
            b'*' => {
                let n = num(&text)?;
                if n < 0 {
                    Resp::Array(None)
                } else {
                    let mut v = Vec::new();
                    for _ in 0..n {
                        v.push(self.resp()?);
                    }
                    Resp::Array(Some(v))
                }
            }
            // RESP3 types a server sends only after HELLO 3; read the null and the rest as text
            b'_' => Resp::Bulk(None),
            _ => Resp::Simple(text),
        })
    }
}

/// One Redis command on its own connection.
pub fn redis(addr: &str, args: &[&[u8]]) -> Net<Resp> {
    let mut s = match connect(addr) {
        Ok(s) => s,
        Err(e) => return Net::Fail(e),
    };
    if let Err(e) = s.write_all(&resp_encode(args)) {
        return Net::Unknown(format!("{addr}: {e}"));
    }
    let mut r = Reader {
        r: s,
        buf: Vec::new(),
        pos: 0,
    };
    match r.resp() {
        Ok(v) => Net::Answer(v),
        Err(e) => Net::Unknown(format!("{addr}: {e}")),
    }
}

/// Parses one RESP answer from bytes (the tests).
pub fn resp_parse(b: &[u8]) -> Option<Resp> {
    Reader {
        r: std::io::empty(),
        buf: b.to_vec(),
        pos: 0,
    }
    .resp()
    .ok()
}

// ---------------------------------------------------------------- HTTP

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Milestone 545 (tentative number): the length that the answer's Content-Length
    /// announced when the server closed the connection before it sent that many bytes (only
    /// from [`http_whole_or_short`]).
    pub short: Option<usize>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
    /// Every value of a header that may come more than once (`Set-Cookie`).
    pub fn all(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

/// An answer's headers, in their order.
type Headers = Vec<(String, String)>;

/// The status, the headers and the offset of the body of an answer whose head is whole.
fn http_head(b: &[u8]) -> Option<(u16, Headers, usize)> {
    let end = b.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&b[..end]).to_string();
    let mut lines = head.split("\r\n");
    let status_line = lines.next()?;
    let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Some((status, headers, end + 4))
}

/// Parses an HTTP/1.1 answer; `None` while it is not whole. The body is read by
/// Content-Length, by chunks, or to the end of the connection (`closed`).
pub fn http_parse(b: &[u8], closed: bool) -> Option<Answer> {
    let (status, headers, end) = http_head(b)?;
    let rest = &b[end..];
    let get = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.clone())
    };
    let no_body = status / 100 == 1 || status == 204 || status == 304;
    let body = if no_body {
        Vec::new()
    } else if let Some(n) = get("content-length").and_then(|v| v.parse::<usize>().ok()) {
        if rest.len() < n {
            return None;
        }
        rest[..n].to_vec()
    } else if get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        let mut o = Vec::new();
        let mut p = 0;
        loop {
            let k = rest[p..].windows(2).position(|w| w == b"\r\n")?;
            let size_text = String::from_utf8_lossy(&rest[p..p + k]).to_string();
            let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
            p += k + 2;
            if size == 0 {
                break;
            }
            if rest.len() < p + size + 2 {
                return None;
            }
            o.extend_from_slice(&rest[p..p + size]);
            p += size + 2;
        }
        o
    } else if closed {
        rest.to_vec()
    } else {
        return None;
    };
    Some(Answer {
        status,
        headers,
        body,
        short: None,
    })
}

/// Milestone 545 (tentative number): an answer whose head is whole and whose body the server
/// ended, by closing the connection, before the length that its Content-Length announced: the
/// bytes it sent, and that length in `short`.
pub fn http_parse_short(b: &[u8]) -> Option<Answer> {
    let (status, headers, end) = http_head(b)?;
    let n = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())?;
    let rest = &b[end..];
    (rest.len() < n).then(|| Answer {
        status,
        headers,
        body: rest.to_vec(),
        short: Some(n),
    })
}

/// One HTTP request on its own connection (`Connection: close`).
pub fn http(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &str,
) -> Net<Answer> {
    http_bytes(addr, method, path, headers, body.as_bytes())
}

/// One HTTP request with a body of bytes.
pub fn http_bytes(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> Net<Answer> {
    exchange(addr, method, path, headers, body, false)
}

/// Milestone 545 (tentative number): one HTTP request for a read. An answer that the server
/// ends before its Content-Length is an answer with the bytes that came and the announced
/// length in [`Answer::short`] (a file server that sends a file's recorded length and then the
/// file, which a power cut left empty), not a connection without a whole answer.
pub fn http_whole_or_short(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &str,
) -> Net<Answer> {
    exchange(addr, method, path, headers, body.as_bytes(), true)
}

fn exchange(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &[u8],
    short_ok: bool,
) -> Net<Answer> {
    let mut s = match connect(addr) {
        Ok(s) => s,
        Err(e) => return Net::Fail(e),
    };
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    let mut typed = false;
    for (k, v) in headers {
        typed |= k.eq_ignore_ascii_case("content-type");
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() || matches!(method, "POST" | "PUT" | "PATCH") {
        if !typed {
            head.push_str("Content-Type: application/json\r\n");
        }
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut req = head.into_bytes();
    req.extend_from_slice(body);
    if let Err(e) = s.write_all(&req) {
        return Net::Unknown(format!("{addr}: {e}"));
    }
    let mut buf = Vec::new();
    let mut b = [0u8; 8192];
    loop {
        match s.read(&mut b) {
            Ok(0) => {
                return match http_parse(&buf, true) {
                    Some(a) => Net::Answer(a),
                    None => match http_parse_short(&buf).filter(|_| short_ok) {
                        Some(a) => Net::Answer(a),
                        None => Net::Unknown(format!("{addr}: the connection closed mid-answer")),
                    },
                }
            }
            Ok(n) => {
                buf.extend_from_slice(&b[..n]);
                if let Some(a) = http_parse(&buf, false) {
                    return Net::Answer(a);
                }
            }
            Err(e) => return Net::Unknown(format!("{addr}: {e}")),
        }
    }
}

/// The value of a JSON field in a text, found by its name: `"field": "text"` or a number
/// (no JSON parser; the first such field wins, at any depth).
pub fn json_field(text: &str, field: &str) -> Option<String> {
    let key = format!("\"{field}\"");
    let mut from = 0;
    while let Some(k) = text[from..].find(&key) {
        let at = from + k + key.len();
        let rest = text[at..].trim_start();
        if let Some(r) = rest.strip_prefix(':') {
            let r = r.trim_start();
            if let Some(s) = r.strip_prefix('"') {
                let mut o = String::new();
                let mut esc = false;
                for c in s.chars() {
                    if esc {
                        o.push(c);
                        esc = false;
                    } else if c == '\\' {
                        esc = true;
                    } else if c == '"' {
                        return Some(o);
                    } else {
                        o.push(c);
                    }
                }
                return None;
            }
            let v: String = r
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
                .collect();
            if !v.is_empty() {
                return Some(v);
            }
        }
        from = at;
    }
    None
}

/// The value at a dotted path of a JSON text: each name is found after the one before it
/// (`data.access_token`, `results.0.id`; a number takes the first element, so it is skipped),
/// and `.` alone is the whole text, a JSON string without its quotes.
pub fn json_path(text: &str, path: &str) -> Option<String> {
    if path == "." {
        let t = text.trim();
        return Some(t.trim_matches('"').to_string()).filter(|s| !s.is_empty());
    }
    let names: Vec<&str> = path
        .split('.')
        .filter(|p| !p.is_empty() && !p.bytes().all(|c| c.is_ascii_digit()))
        .collect();
    let (last, before) = names.split_last()?;
    let mut from = 0;
    for n in before {
        let key = format!("\"{n}\"");
        from += text[from..].find(&key)? + key.len();
    }
    json_field(&text[from..], last)
}
