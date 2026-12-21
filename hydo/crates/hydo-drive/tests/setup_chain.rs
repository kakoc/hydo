//! Milestone 496 (tentative number): an app whose first user's request takes a token that
//! another request gives (a setup token in the public settings). `keep` after a `firstuser`
//! line keeps the answer's field for the next `firstuser` body; several reads of one value are
//! alternatives, and the first that gives it ends them. A `setup` line makes the item that
//! the writes name (a page names its space), and `keep` gives its id to the write. The item's
//! id is the answer's own `id`, not its creator's before it.

use hydo_drive::plan::Plan;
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

/// An app whose setup takes the `setup-token` of its public properties (once; the token is gone
/// after the setup), whose settings need a session, whose sign-in takes the address as the user
/// name and sets a cookie, and whose pages name their space.
fn app(log: Arc<Mutex<Vec<String>>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut users: HashMap<String, String> = HashMap::new();
        let mut spaces: Vec<String> = Vec::new();
        let mut pages: HashMap<String, (String, String)> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let mut w = first.split(' ');
            let method = w.next().unwrap_or("").to_string();
            let path = w.next().unwrap_or("").to_string();
            log.lock().unwrap().push(format!("{method} {path}"));
            let signed = hs
                .iter()
                .any(|(k, v)| k == "cookie" && v.contains("app.SESSION=s-"));
            match (method.as_str(), path.as_str()) {
                ("GET", "/api/session/properties") => {
                    let t = if users.is_empty() {
                        "\"tok-123\""
                    } else {
                        "null"
                    };
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"site-name\":\"x\",\"setup-token\":{t}}}"),
                        "",
                    );
                }
                ("POST", "/api/setup") => {
                    if users.is_empty() && field(&body, "token") == "tok-123" {
                        users.insert(field(&body, "email"), field(&body, "password"));
                        answer(&mut s, "200 OK", "{\"id\":\"s-1\"}", "");
                    } else {
                        answer(&mut s, "403 Forbidden", "\"bad token\"", "");
                    }
                }
                ("POST", "/api/session") => {
                    let (u, p) = (field(&body, "username"), field(&body, "password"));
                    if users.get(&u) == Some(&p) {
                        answer(
                            &mut s,
                            "200 OK",
                            "{\"id\":\"s-1\"}",
                            "Set-Cookie: app.SESSION=s-1; Path=/; HttpOnly\r\n",
                        );
                    } else {
                        answer(&mut s, "401 Unauthorized", "{}", "");
                    }
                }
                _ if !signed => answer(&mut s, "401 Unauthorized", "\"Unauthenticated\"", ""),
                ("POST", "/api/spaces/create") => {
                    spaces.push(field(&body, "name"));
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"data\":{{\"id\":\"sp{}\"}}}}", spaces.len()),
                        "",
                    );
                }
                ("POST", "/api/pages/create") => {
                    let sp = field(&body, "spaceId");
                    if !sp.starts_with("sp") {
                        answer(&mut s, "400 Bad Request", "\"spaceId\"", "");
                        continue;
                    }
                    let id = format!("p{}", pages.len() + 1);
                    pages.insert(id.clone(), (field(&body, "title"), sp));
                    // the page's creator comes before its own id, at the top of the answer
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"creator\":{{\"id\":\"u1\"}},\"id\":\"{id}\"}}"),
                        "",
                    );
                }
                ("POST", "/api/pages/info") => match pages.get(&field(&body, "pageId")) {
                    Some((t, sp)) => answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"data\":{{\"title\":\"{t}\",\"spaceId\":\"{sp}\"}}}}"),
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
fn a_setup_token_from_another_request_and_a_page_in_its_space() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-setup-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = app(log.clone());
    // the settings need a session (401): the public properties give the token
    let plan = format!(
        "resource r0 http {a}\n\
         \x20 firstuser GET /api/setting\n\
         \x20 keep setup_token setup-token\n\
         \x20 firstuser GET /api/session/properties\n\
         \x20 keep setup_token setup-token\n\
         \x20 firstuser GET /api/session/other\n\
         \x20 keep setup_token setup-token\n\
         \x20 firstuser POST /api/setup {{\"token\":\"{{setup_token}}\",\"user\":{{\"email\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-pass-1\"}},\"prefs\":{{\"site_name\":\"hydo\"}}}}\n\
         \x20 login POST /api/session {{\"username\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-pass-1\"}}\n\
         \x20 token auto\n\
         \x20 setup POST /api/spaces/create {{\"name\":\"{{v}}\",\"slug\":\"{{v}}\"}}\n\
         \x20 keep space id\n\
         \x20 write POST /api/pages/create {{\"title\":\"{{v}}\",\"spaceId\":\"{{space}}\"}}\n\
         \x20 sid json id\n\
         \x20 read POST /api/pages/info {{\"pageId\":\"{{sid}}\"}}\n"
    );
    let p = Plan::parse(&plan).unwrap();
    let r = &p.resources[0];
    assert_eq!(r.firstuser.len(), 4);
    assert_eq!(
        r.firstuser[1].1.keep,
        vec![("setup_token".to_string(), "setup-token".to_string())]
    );
    assert!(r.firstuser[3].1.keep.is_empty());
    assert_eq!(
        r.setup[0].keep,
        vec![("space".to_string(), "id".to_string())]
    );
    std::fs::write(dir.join("plan.conf"), &plan).unwrap();
    std::env::set_var("HYDO_DRIVE_CONF", dir.join("plan.conf"));
    std::env::set_var("HYDO_HIST_OUT", dir.join("hist"));
    std::env::set_var("HYDO_OUTCOMES", dir.join("outcomes"));
    std::env::set_var("HYDO_ACKED", dir.join("acked"));
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let c = hydo_drive::main_with(&["init".to_string()], &mut o, &mut e);
    let out = String::from_utf8_lossy(&o).to_string();
    assert_eq!(c, 0, "{out} {}", String::from_utf8_lossy(&e));
    assert!(out.contains("r0 takes a write and shows it"), "{out}");
    let seen = log.lock().unwrap().clone();
    // the third read is left out: the second gave the token
    assert_eq!(
        seen[..6],
        [
            "GET /api/setting",
            "GET /api/session/properties",
            "POST /api/setup",
            "POST /api/session",
            "POST /api/spaces/create",
            "POST /api/pages/create",
        ],
        "{seen:?}"
    );
    // a `keep` before any `setup` or `firstuser` line is refused
    let e = Plan::parse(&format!(
        "resource r2 http {a}\n  keep x id\n  write POST /x {{}}\n  read /x\n"
    ))
    .unwrap_err();
    assert!(e.contains("follows a `setup` or a `firstuser` line"), "{e}");
    // a `keep` after a `setup` belongs to it, also when a `firstuser` line came before
    let p = Plan::parse(&format!(
        "resource r3 http {a}\n  firstuser GET /p\n  keep t token\n  firstuser POST /s {{}}\n  login POST /l {{}}\n  token auto\n  setup POST /c {{}}\n  keep c id\n  write POST /x {{}}\n  read /x\n"
    ))
    .unwrap();
    assert_eq!(p.resources[0].firstuser[0].1.keep.len(), 1);
    assert_eq!(p.resources[0].setup[0].keep.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
