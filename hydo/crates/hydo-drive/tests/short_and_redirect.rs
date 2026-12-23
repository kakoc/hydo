//! Milestone 545 (tentative number): a read that the server answers with less than it
//! announced, or with a redirect, is judged.
//!
//! Campaign V's file server kept each upload's row with its size and, after a power cut, an
//! empty file: its download answered `200` with the recorded `Content-Length` and no body, and
//! closed the connection. hydo-drive took that for "no answer", so every power cut ended as
//! `ERROR check could not be evaluated` instead of a lost write. A link shortener's read answered
//! `302`, also "no answer". Now an answer that ends early is the server's answer (the bytes it
//! has), a redirect on the same server is followed, one to another server is judged by its
//! `Location`, and one to a sign-in page stays no answer.

use hydo_drive::net;
use hydo_drive::plan::Plan;
use hydo_drive::{read_item, same_server, signin_path, Found};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

fn read_request(s: &mut TcpStream) -> (String, String) {
    let mut buf = Vec::new();
    let mut b = [0u8; 8192];
    loop {
        let k = s.read(&mut b).unwrap_or(0);
        if k == 0 {
            break;
        }
        buf.extend_from_slice(&b[..k]);
        if let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..h]).to_string();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if buf.len() >= h + 4 + len {
                let first = head.lines().next().unwrap_or("").to_string();
                let body = String::from_utf8_lossy(&buf[h + 4..h + 4 + len]).to_string();
                return (first, body);
            }
        }
    }
    (String::new(), String::new())
}

/// An answer that announces `len` bytes and sends `body` (fewer when the file is lost).
fn answer(s: &mut TcpStream, status: &str, len: usize, body: &str, extra: &str) {
    let _ = s.write_all(
        format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\n{extra}\r\n{body}").as_bytes(),
    );
}

/// A file server: `POST /files` keeps the body's value and answers its id; `GET /raw/<id>`
/// answers the value, or, once `lost` is set, the recorded length and no body (the file that
/// a power cut emptied); `GET /old/<id>` redirects to `/raw/<id>`, `GET /abs/<id>` to the
/// same with the server's address; `GET /gone/<id>` redirects to `/404`, which answers 404;
/// `GET /link/<id>` redirects to another server with the value in its address; `GET
/// /private/<id>` redirects to `/login`.
fn app(lost: Arc<Mutex<bool>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    let me = a.clone();
    thread::spawn(move || {
        let mut files: HashMap<String, String> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, body) = read_request(&mut s);
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            let id = path.rsplit('/').next().unwrap_or("").to_string();
            let v = files.get(&id).cloned();
            if first.starts_with("POST /files ") {
                let id = format!("f{}", files.len() + 1);
                files.insert(id.clone(), hydo_drive::net::json_field(&body, "v").unwrap());
                let b = format!("{{\"id\":\"{id}\"}}");
                answer(&mut s, "201 Created", b.len(), &b, "");
            } else if path.starts_with("/raw/") {
                match v {
                    Some(v) if *lost.lock().unwrap() => answer(&mut s, "200 OK", v.len(), "", ""),
                    Some(v) => answer(&mut s, "200 OK", v.len(), &v, ""),
                    None => answer(&mut s, "404 Not Found", 2, "{}", ""),
                }
            } else if path.starts_with("/old/") {
                answer(
                    &mut s,
                    "302 Found",
                    0,
                    "",
                    &format!("Location: /raw/{id}\r\n"),
                );
            } else if path.starts_with("/abs/") {
                let loc = format!("Location: http://{me}/raw/{id}\r\n");
                answer(&mut s, "301 Moved Permanently", 0, "", &loc);
            } else if path.starts_with("/gone/") {
                answer(&mut s, "302 Found", 0, "", "Location: /404\r\n");
            } else if path == "/404" {
                answer(&mut s, "404 Not Found", 2, "{}", "");
            } else if path.starts_with("/link/") {
                let to = match v {
                    Some(v) if !*lost.lock().unwrap() => format!("https://example.com/{v}"),
                    _ => "https://example.com/".to_string(),
                };
                answer(&mut s, "302 Found", 0, "", &format!("Location: {to}\r\n"));
            } else if path.starts_with("/private/") {
                answer(&mut s, "302 Found", 0, "", "Location: /login?next=x\r\n");
            } else {
                answer(&mut s, "400 Bad Request", 2, "{}", "");
            }
        }
    });
    a
}

fn run(args: &[&str]) -> (i32, String) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let c = hydo_drive::main_with(&args, &mut o, &mut e);
    (
        c,
        format!(
            "{}{}",
            String::from_utf8_lossy(&o),
            String::from_utf8_lossy(&e)
        ),
    )
}

#[test]
fn the_parts_of_a_read() {
    // an answer whose server closed before its Content-Length
    let a = net::http_parse_short(b"HTTP/1.1 200 OK\r\nContent-Length: 1542\r\n\r\n").unwrap();
    assert_eq!((a.status, a.body.len(), a.short), (200, 0, Some(1542)));
    let a = net::http_parse_short(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nab").unwrap();
    assert_eq!((a.body, a.short), (b"ab".to_vec(), Some(5)));
    // a whole answer, or one without a length, is not short
    assert!(net::http_parse_short(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nab").is_none());
    assert!(net::http_parse_short(b"HTTP/1.1 200 OK\r\n\r\nab").is_none());
    assert!(net::http_parse_short(b"HTTP/1.1 200 OK\r\nContent-Le").is_none());
    // where a redirect leads
    assert_eq!(same_server("app:3000", "/raw/x"), Some("/raw/x".into()));
    assert_eq!(
        same_server("app:3000", "http://app:3000/raw/x"),
        Some("/raw/x".into())
    );
    assert_eq!(
        same_server("127.0.0.1:3000", "http://localhost:3000?x=1"),
        Some("/?x=1".into())
    );
    assert_eq!(same_server("app:80", "http://app/"), Some("/".into()));
    assert_eq!(same_server("app:3000", "http://app:3001/raw/x"), None);
    assert_eq!(same_server("app:3000", "https://app:3000/raw/x"), None);
    assert_eq!(same_server("app:3000", "//other/raw/x"), None);
    assert_eq!(same_server("app:3000", "http://example.com/x"), None);
    assert!(signin_path("/login?next=/x"));
    assert!(signin_path("/users/sign_in"));
    assert!(signin_path("/auth/signin"));
    assert!(!signin_path("/raw/f1"));
    assert!(!signin_path("/404"));
}

#[test]
fn a_short_answer_and_redirects_are_judged() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-short-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lost = Arc::new(Mutex::new(false));
    let a = app(lost.clone());
    let plan = format!(
        "settle 1\n\
         resource r1 http {a}\n\
         \x20 write POST /files {{\"v\":\"{{v}}\"}}\n\
         \x20 sid json id\n\
         \x20 read /raw/{{sid}}\n"
    );
    std::fs::write(dir.join("plan.conf"), &plan).unwrap();
    let outcomes = dir.join("outcomes");
    std::env::set_var("HYDO_DRIVE_CONF", dir.join("plan.conf"));
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    std::env::set_var("HYDO_HIST_OUT", dir.join("hist"));
    std::env::set_var("HYDO_OUTCOMES", &outcomes);
    std::env::set_var("HYDO_ACKED", dir.join("acked"));
    for id in ["1", "2", "3"] {
        std::env::set_var("HYDO_CMD_ID", id);
        let (c, out) = run(&["write"]);
        assert_eq!(c, 0, "{out}");
    }
    let (c, out) = run(&["readback"]);
    assert_eq!(c, 0, "{out}");
    assert!(
        out.contains("read back 3 of 3 items: 0 acknowledged items missing, 0 without"),
        "{out}"
    );

    // the reads one by one, with the plan's resource and other read paths
    let p = Plan::parse(&plan).unwrap();
    let r = &p.resources[0];
    let with_read = |path: &str| {
        let mut r = r.clone();
        r.reads[0].path = path.to_string();
        r
    };
    let item = "r1-1";
    assert_eq!(read_item(r, &r.addr, item, "f1"), Found::Yes);
    // a redirect on the same server is followed, by a path or by the server's address
    let old = with_read("/old/{sid}");
    assert_eq!(read_item(&old, &old.addr, item, "f1"), Found::Yes);
    let abs = with_read("/abs/{sid}");
    assert_eq!(read_item(&abs, &abs.addr, item, "f1"), Found::Yes);
    // a redirect to a not-found page is the item's absence
    let gone = with_read("/gone/{sid}");
    assert!(
        matches!(read_item(&gone, &gone.addr, item, "f1"), Found::No(w) if w.contains("redirected to GET /404") && w.ends_with(": 404")),
    );
    // a redirect to another server is judged by its address
    let link = with_read("/link/{sid}");
    assert_eq!(read_item(&link, &link.addr, item, "f1"), Found::Yes);
    // a redirect to a sign-in page is no answer
    let private = with_read("/private/{sid}");
    assert!(
        matches!(read_item(&private, &private.addr, item, "f1"), Found::NoAnswer(w) if w.contains("a sign-in page")),
    );

    // the power cut: every file is empty, and the server still announces its length
    *lost.lock().unwrap() = true;
    let got = read_item(r, &r.addr, item, "f1");
    assert!(
        matches!(&got, Found::No(w) if w.contains("answered 200 without") && w.contains("announced 9 bytes and ended")),
        "{got:?}"
    );
    assert!(
        matches!(read_item(&link, &link.addr, item, "f1"), Found::No(w) if w.contains("to https://example.com/, without")),
    );
    // before Milestone 545 this was `0 acknowledged items missing, 3 without an answer`, which
    // hydo reported as a check that could not be evaluated
    let (c, out) = run(&["readback"]);
    assert_eq!(c, 0, "{out}");
    assert!(
        out.contains("read back 3 of 3 items: 3 acknowledged items missing, 0 without"),
        "{out}"
    );
    assert!(out.contains("was acknowledged and is not there"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}
