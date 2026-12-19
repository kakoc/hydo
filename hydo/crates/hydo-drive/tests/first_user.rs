//! Milestone 493 (tentative number): an app whose first user a request makes. `init` tries the
//! plan's `login` lines in order, each after its `firstuser` requests, and keeps the first that
//! signs in; `token auto` takes a token field or the answer's cookies; a read can be a POST with
//! a body (an API whose reads are POSTs).

use hydo_drive::plan::{Plan, Token};
use hydo_drive::{read_item, write_item, Found, Outcome};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

fn read_request(s: &mut TcpStream) -> (String, Vec<(String, String)>, String) {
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
                let mut lines = head.lines();
                let first = lines.next().unwrap_or("").to_string();
                let hs = lines
                    .filter_map(|l| l.split_once(": "))
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                    .collect();
                let body = String::from_utf8_lossy(&buf[h + 4..h + 4 + len]).to_string();
                return (first, hs, body);
            }
        }
    }
    (String::new(), Vec::new(), String::new())
}

fn answer(s: &mut TcpStream, status: &str, body: &str, extra: &str) {
    let _ = s.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
}

fn field(body: &str, k: &str) -> String {
    hydo_drive::net::json_field(body, k).unwrap_or_default()
}

/// An app without users until `POST /api/auth/setup` makes the first one (once; then 403). The
/// sign-in sets a cookie, the answers are wrapped in `data`, and the reads are POSTs.
fn app(log: Arc<Mutex<Vec<String>>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut users: HashMap<String, String> = HashMap::new();
        let mut items: HashMap<String, String> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            log.lock().unwrap().push(path.clone());
            let signed = hs
                .iter()
                .any(|(k, v)| k == "cookie" && v.contains("authToken=t-"));
            match path.as_str() {
                "/api/auth/setup" if users.is_empty() => {
                    users.insert(field(&body, "email"), field(&body, "password"));
                    answer(&mut s, "200 OK", "{\"data\":{\"id\":\"w1\"}}", "");
                }
                "/api/auth/setup" => answer(&mut s, "403 Forbidden", "{\"message\":\"done\"}", ""),
                "/api/auth/login" => {
                    let (e, p) = (field(&body, "email"), field(&body, "password"));
                    if users.get(&e) == Some(&p) {
                        answer(
                            &mut s,
                            "200 OK",
                            "{\"success\":true}",
                            "Set-Cookie: authToken=t-1; Path=/; HttpOnly\r\nSet-Cookie: theme=; Path=/\r\n",
                        );
                    } else {
                        answer(&mut s, "401 Unauthorized", "{\"message\":\"no\"}", "");
                    }
                }
                _ if !signed => answer(&mut s, "401 Unauthorized", "{}", ""),
                "/api/spaces/create" => {
                    let id = format!("s{}", items.len() + 1);
                    items.insert(id.clone(), field(&body, "name"));
                    answer(
                        &mut s,
                        "200 OK",
                        &format!(
                            "{{\"data\":{{\"id\":\"{id}\",\"name\":\"{}\"}}}}",
                            items[&id]
                        ),
                        "",
                    );
                }
                "/api/spaces/info" => match items.get(&field(&body, "spaceId")) {
                    Some(n) => answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"data\":{{\"name\":\"{n}\"}}}}"),
                        "",
                    ),
                    None => answer(&mut s, "404 Not Found", "{}", ""),
                },
                _ => answer(&mut s, "404 Not Found", "{}", ""),
            }
        }
    });
    a
}

#[test]
fn the_first_sign_in_that_works() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-first-user-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = app(log.clone());
    // a documented default that this app does not have, then the first user that a request
    // makes
    let plan = format!(
        "resource r1 http {a}\n\
         \x20 login POST /api/auth/login {{\"email\":\"admin@example.com\",\"password\":\"admin\"}}\n\
         \x20 firstuser POST /api/auth/setup {{\"name\":\"hydo-drive\",\"email\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-1\"}}\n\
         \x20 login POST /api/auth/login {{\"email\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-1\"}}\n\
         \x20 token auto\n\
         \x20 write POST /api/spaces/create {{\"name\":\"{{v}}\",\"slug\":\"{{v}}\"}}\n\
         \x20 sid json id\n\
         \x20 read POST /api/spaces/info {{\"spaceId\":\"{{sid}}\"}}\n"
    );
    let p = Plan::parse(&plan).unwrap();
    let r = &p.resources[0];
    assert_eq!(r.logins.len(), 2);
    assert_eq!(r.firstuser.len(), 1);
    assert_eq!(r.firstuser[0].0, 1);
    assert_eq!(r.tokens, vec![Token::Auto]);
    assert_eq!(r.reads[0].method, "POST");
    std::fs::write(dir.join("plan.conf"), &plan).unwrap();
    std::env::set_var("HYDO_DRIVE_CONF", dir.join("plan.conf"));
    std::env::set_var("HYDO_HIST_OUT", dir.join("hist"));
    std::env::set_var("HYDO_OUTCOMES", dir.join("outcomes"));
    std::env::set_var("HYDO_ACKED", dir.join("acked"));
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let c = hydo_drive::main_with(&["init".to_string()], &mut o, &mut e);
    let out = String::from_utf8_lossy(&o).to_string();
    assert_eq!(c, 0, "{out} {}", String::from_utf8_lossy(&e));
    assert!(
        out.contains("r1 signs in with login line 2 of 2 (POST /api/auth/login)"),
        "{out}"
    );
    assert!(out.contains("r1 takes a write and shows it"), "{out}");
    // the session is the cookie with a value, and the sign-in that worked is kept
    let session = std::fs::read_to_string(dir.join("state/r1.session")).unwrap();
    assert_eq!(session, "Cookie\tauthToken=t-1\n");
    assert_eq!(
        std::fs::read_to_string(dir.join("state/r1.signin")).unwrap(),
        "1\n"
    );
    // a sign-in after the session is gone (a restart) tries the kept line first
    std::fs::remove_file(dir.join("state/r1.session")).unwrap();
    log.lock().unwrap().clear();
    let o = write_item(r, "r1-5");
    let Outcome::Ack(sid) = o else {
        panic!("{o:?}")
    };
    assert_eq!(
        log.lock().unwrap().as_slice(),
        ["/api/auth/login", "/api/spaces/create"]
    );
    assert!(matches!(read_item(r, &r.addr, "r1-5", &sid), Found::Yes));
    assert!(matches!(read_item(r, &r.addr, "r1-6", "s99"), Found::No(_)));
    // no sign-in works: init says which lines to fix
    let bad = plan.replace("Hydo-drive-1\"}\n  token", "other\"}\n  token");
    std::fs::write(dir.join("plan.conf"), &bad).unwrap();
    let _ = std::fs::remove_dir_all(dir.join("state"));
    let mut o = Vec::new();
    let c = hydo_drive::main_with(&["init".to_string()], &mut o, &mut e);
    let out = String::from_utf8_lossy(&o).to_string();
    assert_eq!(c, 3, "{out}");
    assert!(out.contains("no sign-in worked"), "{out}");
    assert!(
        out.contains("firstuser POST /api/auth/setup answered 403"),
        "{out}"
    );
    // a firstuser line needs a login line after it
    let e = Plan::parse(&format!(
        "resource r2 http {a}\n  login POST /l {{}}\n  firstuser POST /s {{}}\n  token auto\n  write POST /x {{}}\n  read /x\n"
    ))
    .unwrap_err();
    assert!(e.contains("needs a `login` line after it"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}
