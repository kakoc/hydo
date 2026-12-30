//! seats: a ticket office over HTTP with a race between two threads of one process, for hydo's
//! race finder (docs/design/race-finder.md, Milestone 565, tentative number).
//!
//! Each connection is served by a thread of its own, and the threads share the count of free
//! seats in memory. A sale reads the count, stamps the sale with the time, writes a line to the
//! log, and stores the count less one. Without a lock, two sales whose threads switch between
//! the read and the store sell the same seat twice. With `--lock` a mutex holds the whole sale:
//! the fixed version.
//!
//! - `GET /buy?who=<name>`: `200 seat <n>` for a sale, `409 sold out` when no seat is left.
//!   Each sale is appended to the journal (`/data/seats/tickets`, one line `<seat> <who>`).
//! - `GET /stats`: `free=<n>`.
//!
//! `seats [--lock] [--seats N]` (default 3 seats; the example sells 20) listens on 0.0.0.0:8080.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// The free seats, shared by every connection's thread.
static FREE: AtomicI64 = AtomicI64::new(0);
/// The lock of the fixed version: one sale at a time.
static SALE: Mutex<()> = Mutex::new(());

const JOURNAL: &str = "/data/seats/tickets";

/// One sale: the check (the free count), the stamp and the log line, then the act (the store).
/// Without `locked` the read and the store are two steps, and another thread can run between them.
fn sell(who: &str, locked: bool, journal: &Mutex<File>) -> Option<i64> {
    let _held = locked.then(|| SALE.lock().unwrap_or_else(|e| e.into_inner()));
    let free = FREE.load(SeqCst);
    if free <= 0 {
        return None;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    eprintln!("seats: {stamp} seat {free} to {who}");
    FREE.store(free - 1, SeqCst);
    let mut j = journal.lock().unwrap_or_else(|e| e.into_inner());
    let _ = writeln!(j, "{free} {who}");
    let _ = j.sync_data();
    Some(free)
}

fn answer(s: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn serve(mut s: TcpStream, locked: bool, journal: &Mutex<File>) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16384 {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let path = head.split_whitespace().nth(1).unwrap_or("/");
    if let Some(q) = path.strip_prefix("/buy") {
        let who = q
            .trim_start_matches('?')
            .split('&')
            .find_map(|kv| kv.strip_prefix("who="))
            .unwrap_or("-");
        match sell(who, locked, journal) {
            Some(n) => answer(&mut s, "200 OK", &format!("seat {n}\n")),
            None => answer(&mut s, "409 Conflict", "sold out\n"),
        }
    } else if path == "/stats" {
        answer(&mut s, "200 OK", &format!("free={}\n", FREE.load(SeqCst)));
    } else {
        answer(&mut s, "404 Not Found", "no such page\n");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let locked = args.iter().any(|a| a == "--lock");
    let seats = args
        .iter()
        .position(|a| a == "--seats")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    // a restart keeps the seats that the journal sold
    let sold = std::fs::read_to_string(JOURNAL)
        .map(|t| t.lines().count() as i64)
        .unwrap_or(0);
    FREE.store((seats - sold).max(0), SeqCst);
    let journal = OpenOptions::new()
        .create(true)
        .append(true)
        .open(JOURNAL)
        .expect("the journal /data/seats/tickets");
    let journal: &'static Mutex<File> = Box::leak(Box::new(Mutex::new(journal)));
    let l = TcpListener::bind("0.0.0.0:8080").expect("port 8080");
    eprintln!("seats: {} free of {seats}, lock {locked}", FREE.load(SeqCst));
    for c in l.incoming().flatten() {
        std::thread::spawn(move || serve(c, locked, journal));
    }
}
