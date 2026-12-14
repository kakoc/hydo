//! NATS with JetStream: one request on its own connection (`CONNECT`, a reply inbox, `PUB`, the
//! answer `MSG` or `HMSG`). A publish to a stream's subject is answered by JetStream with
//! `{"stream":..,"seq":N}` once the stream stored it; an answer with headers `NATS/1.0 503`
//! says that no stream listens (no effect). The read is the stream's `MSG.GET` of the item's
//! subject (`last_by_subj`).

use crate::bits;
use crate::net::{timeout, Net};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};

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

/// An answer: its headers' status line (`NATS/1.0 503`, empty without headers) and payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub status: String,
    pub data: Vec<u8>,
}

/// One request: `payload` to `subject`, the first answer on the inbox. No connection, the
/// server's refusal before the publish (`-ERR`), or an answer `503` (no responders) is `Fail`;
/// a connection that ends after the publish without an answer is `Unknown`.
pub fn request(addr: &str, subject: &str, payload: &[u8]) -> Net<Msg> {
    let s = match connect(addr) {
        Ok(s) => s,
        Err(e) => return Net::Fail(e),
    };
    let mut w = match s.try_clone() {
        Ok(w) => w,
        Err(e) => return Net::Fail(format!("{addr}: {e}")),
    };
    let mut r = BufReader::new(s);
    let mut line = String::new();
    match r.read_line(&mut line) {
        Ok(n) if n > 0 && line.starts_with("INFO ") => {}
        Ok(_) => return Net::Fail(format!("{addr}: no INFO from the server: {}", line.trim())),
        Err(e) => return Net::Fail(format!("{addr}: {e}")),
    }
    let inbox = "_INBOX.hydodrive";
    let mut req = format!(
        "CONNECT {{\"verbose\":false,\"pedantic\":false,\"headers\":true,\"no_responders\":true,\"name\":\"hydo-drive\"}}\r\nSUB {inbox} 1\r\nPING\r\n"
    )
    .into_bytes();
    if let Err(e) = w.write_all(&req) {
        return Net::Fail(format!("{addr}: {e}"));
    }
    // the PONG says the subscription is in place before the publish
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) => return Net::Fail(format!("{addr}: closed before the publish")),
            Ok(_) if line.starts_with("PONG") => break,
            Ok(_) if line.starts_with("-ERR") => {
                return Net::Fail(format!("{addr}: {}", line.trim()))
            }
            Ok(_) => {}
            Err(e) => return Net::Fail(format!("{addr}: {e}")),
        }
    }
    req = format!("PUB {subject} {inbox} {}\r\n", payload.len()).into_bytes();
    req.extend_from_slice(payload);
    req.extend_from_slice(b"\r\n");
    if let Err(e) = w.write_all(&req) {
        return Net::Unknown(format!("{addr}: {e}"));
    }
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) => return Net::Unknown(format!("{addr}: closed without an answer")),
            Err(e) => return Net::Unknown(format!("{addr}: {e}")),
            Ok(_) => {}
        }
        let l = line.trim_end();
        if l == "PING" {
            let _ = w.write_all(b"PONG\r\n");
            continue;
        }
        if l.starts_with("-ERR") {
            return Net::Unknown(format!("{addr}: {l}"));
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        let (hlen, total) = match f.first() {
            // MSG <subject> <sid> [reply] <bytes>
            Some(&"MSG") => (0usize, f.last().and_then(|x| x.parse().ok())),
            // HMSG <subject> <sid> [reply] <header bytes> <total bytes>
            Some(&"HMSG") if f.len() >= 5 => (
                f[f.len() - 2].parse().unwrap_or(0),
                f.last().and_then(|x| x.parse().ok()),
            ),
            _ => continue,
        };
        let Some(total) = total else {
            return Net::Unknown(format!("{addr}: a malformed answer: {l}"));
        };
        let mut b = vec![0u8; total + 2];
        if let Err(e) = r.read_exact(&mut b) {
            return Net::Unknown(format!("{addr}: {e}"));
        }
        b.truncate(total);
        let status = if hlen > 0 {
            String::from_utf8_lossy(&b[..hlen.min(b.len())])
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        } else {
            String::new()
        };
        let m = Msg {
            status: status.clone(),
            data: b[hlen.min(b.len())..].to_vec(),
        };
        if status.starts_with("NATS/1.0 503") {
            return Net::Fail(format!("{addr}: no stream listens on {subject}"));
        }
        return Net::Answer(m);
    }
}

/// The server answers a PING.
pub fn ping(addr: &str) -> bool {
    let Ok(s) = connect(addr) else { return false };
    let Ok(mut w) = s.try_clone() else {
        return false;
    };
    let mut r = BufReader::new(s);
    let mut line = String::new();
    if r.read_line(&mut line).is_err() || !line.starts_with("INFO ") {
        return false;
    }
    if w.write_all(b"CONNECT {\"verbose\":false}\r\nPING\r\n")
        .is_err()
    {
        return false;
    }
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(n) if n > 0 && line.starts_with("PONG") => return true,
            Ok(n) if n > 0 => {}
            _ => return false,
        }
    }
}

/// The subject of an item in a stream.
pub fn subject(stream: &str, item: &str) -> String {
    format!("{stream}.{item}")
}

/// The JetStream API's error code in an answer, if it is an error.
pub fn api_error(text: &str) -> Option<String> {
    if !text.contains("\"error\"") {
        return None;
    }
    Some(
        crate::net::json_path(text, "error.err_code")
            .or_else(|| crate::net::json_path(text, "error.code"))
            .unwrap_or_else(|| "?".into()),
    )
}

/// The stream's create request.
pub fn create_body(stream: &str, replicas: u32) -> String {
    format!(
        "{{\"name\":\"{stream}\",\"subjects\":[\"{stream}.>\"],\"storage\":\"file\",\"num_replicas\":{replicas}}}"
    )
}

/// The data of a `MSG.GET` answer.
pub fn message_data(text: &str) -> Option<Vec<u8>> {
    bits::b64_decode(&crate::net::json_path(text, "message.data")?)
}
