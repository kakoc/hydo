//! leaky: a small key/value service in two parts, with leaks to plant (the leak finder's example,
//! Milestone 568, tentative number, docs/design/leak-finder.md).
//!
//! - `leaky store PORT`: the store. It keeps the values in memory and answers lines over TCP
//!   (`SET k v` -> `OK`, `GET k` -> the value or `NONE`), one thread per connection.
//! - `leaky front PORT STORE_PORT LEAK`: the front. It answers HTTP (`/set?k=..&v=..`,
//!   `/get?k=..`, `/health`) and keeps one connection to the store, which it opens again when the
//!   store goes away. `LEAK` plants one leak:
//!   - `none`: no leak;
//!   - `fd`: each request opens the request log and never closes it (one file per request);
//!   - `buffer`: each request keeps a buffer of 128 KiB (anonymous memory per request);
//!   - `reconnect`: after the front opened its connection to the store again, each request opens
//!     one more connection to the store and never closes it (one socket per request on both
//!     sides, only after a reconnect).
//! - `leaky set PORT K V`, `leaky get PORT K`, `leaky ping PORT`: the client, with a 2 s
//!   deadline. `set` exits 0 when the front answered `OK`; `get` prints the value.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(2);

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
    let code = match arg(1).as_str() {
        "store" => store(&arg(2)),
        "front" => front(&arg(2), &arg(3), &arg(4)),
        "set" => client(
            &arg(2),
            &format!("/set?k={}&v={}", arg(3), arg(4)),
            Some("OK"),
        ),
        "get" => client(&arg(2), &format!("/get?k={}", arg(3)), None),
        "ping" => client(&arg(2), "/health", Some("ok")),
        _ => {
            eprintln!("usage: leaky store PORT | front PORT STORE_PORT none|fd|buffer|reconnect | set PORT K V | get PORT K | ping PORT");
            2
        }
    };
    std::process::exit(code);
}

fn store(port: &str) -> i32 {
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    let data: Arc<Mutex<HashMap<String, String>>> = Arc::default();
    for c in l.incoming().flatten() {
        let data = data.clone();
        std::thread::spawn(move || {
            let mut w = match c.try_clone() {
                Ok(w) => w,
                Err(_) => return,
            };
            for line in BufReader::new(c).lines() {
                let Ok(line) = line else { return };
                let mut p = line.splitn(3, ' ');
                let reply = match (p.next(), p.next(), p.next()) {
                    (Some("SET"), Some(k), Some(v)) => {
                        data.lock().unwrap().insert(k.into(), v.into());
                        "OK".to_string()
                    }
                    (Some("GET"), Some(k), None) => data
                        .lock()
                        .unwrap()
                        .get(k)
                        .cloned()
                        .unwrap_or_else(|| "NONE".into()),
                    (Some("PING"), None, None) => "PONG".into(),
                    _ => "ERR".into(),
                };
                if w.write_all(format!("{reply}\n").as_bytes()).is_err() {
                    return;
                }
            }
        });
    }
    0
}

/// The front's connection to the store.
struct Conn {
    r: BufReader<TcpStream>,
    w: TcpStream,
}

impl Conn {
    fn open(port: &str) -> std::io::Result<Conn> {
        let w = TcpStream::connect(format!("127.0.0.1:{port}"))?;
        w.set_read_timeout(Some(DEADLINE))?;
        Ok(Conn {
            r: BufReader::new(w.try_clone()?),
            w,
        })
    }

    fn ask(&mut self, line: &str) -> std::io::Result<String> {
        self.w.write_all(format!("{line}\n").as_bytes())?;
        let mut s = String::new();
        if self.r.read_line(&mut s)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(s.trim_end().to_string())
    }
}

struct Front {
    store: String,
    leak: String,
    conn: Mutex<Option<Conn>>,
    opened: Mutex<u64>,
    reconnected: Mutex<bool>,
    kept: Mutex<Vec<Vec<u8>>>,
}

impl Front {
    /// One line to the store over the kept connection, opened again once when it failed.
    fn ask(&self, line: &str) -> Option<String> {
        let mut c = self.conn.lock().unwrap();
        for _ in 0..2 {
            if c.is_none() {
                *c = Conn::open(&self.store).ok();
                if c.is_some() {
                    // a second opening is a reconnect
                    let mut opened = self.opened.lock().unwrap();
                    *opened += 1;
                    if *opened > 1 {
                        *self.reconnected.lock().unwrap() = true;
                    }
                }
            }
            match c.as_mut().map(|x| x.ask(line)) {
                Some(Ok(r)) => return Some(r),
                _ => {
                    // the store went away: the next attempt opens the connection again
                    if c.is_some() {
                        *c = None;
                        continue;
                    }
                    return None;
                }
            }
        }
        None
    }

    fn plant(&self) {
        match self.leak.as_str() {
            "fd" => {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/data/front/requests.log")
                {
                    let _ = f.write_all(b"request\n");
                    std::mem::forget(f);
                }
            }
            "buffer" => self.kept.lock().unwrap().push(vec![7u8; 128 << 10]),
            "reconnect" if *self.reconnected.lock().unwrap() => {
                if let Ok(mut c) = Conn::open(&self.store) {
                    let _ = c.ask("PING");
                    std::mem::forget(c);
                }
            }
            _ => {}
        }
    }

    fn answer(&self, path: &str) -> (u16, String) {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let q: HashMap<&str, &str> = query.split('&').filter_map(|p| p.split_once('=')).collect();
        match (route, q.get("k"), q.get("v")) {
            ("/health", _, _) => (200, "ok".into()),
            ("/set", Some(k), Some(v)) => {
                self.plant();
                match self.ask(&format!("SET {k} {v}")) {
                    Some(r) if r == "OK" => (200, r),
                    Some(r) => (500, r),
                    None => (503, "the store does not answer".into()),
                }
            }
            ("/get", Some(k), None) => {
                self.plant();
                match self.ask(&format!("GET {k}")) {
                    Some(r) => (200, r),
                    None => (503, "the store does not answer".into()),
                }
            }
            _ => (404, "no such route".into()),
        }
    }
}

fn front(port: &str, store: &str, leak: &str) -> i32 {
    let f = Arc::new(Front {
        store: store.to_string(),
        leak: leak.to_string(),
        conn: Mutex::new(None),
        opened: Mutex::new(0),
        reconnected: Mutex::new(false),
        kept: Mutex::new(Vec::new()),
    });
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    for c in l.incoming().flatten() {
        let f = f.clone();
        std::thread::spawn(move || {
            let _ = c.set_read_timeout(Some(DEADLINE));
            let mut r = BufReader::new(match c.try_clone() {
                Ok(x) => x,
                Err(_) => return,
            });
            let mut first = String::new();
            if r.read_line(&mut first).is_err() {
                return;
            }
            // the headers, up to the empty line
            loop {
                let mut h = String::new();
                match r.read_line(&mut h) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if h.trim().is_empty() => break,
                    Ok(_) => {}
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("/");
            let (code, body) = f.answer(path);
            let mut w = c;
            let _ = w.write_all(
                format!(
                    "HTTP/1.0 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = w.shutdown(Shutdown::Both);
        });
    }
    0
}

fn client(port: &str, path: &str, want: Option<&str>) -> i32 {
    let Ok(mut c) = TcpStream::connect(format!("127.0.0.1:{port}")) else {
        eprintln!("no connection to 127.0.0.1:{port}");
        return 1;
    };
    let _ = c.set_read_timeout(Some(DEADLINE));
    if c.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())
        .is_err()
    {
        return 1;
    }
    let mut s = String::new();
    if c.read_to_string(&mut s).is_err() {
        eprintln!("no answer from 127.0.0.1:{port}");
        return 1;
    }
    let ok = s.starts_with("HTTP/1.0 200");
    let body = s.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
    match want {
        Some(w) if ok && body == w => 0,
        None if ok => {
            println!("{body}");
            0
        }
        _ => {
            eprintln!("{}", s.lines().next().unwrap_or("no answer"));
            1
        }
    }
}
