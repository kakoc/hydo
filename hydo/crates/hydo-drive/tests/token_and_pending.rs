//! Milestone 503 (tentative number): two sign-ins that `hydo onboard --auto` now writes.
//!
//! - An account without a password: the sign-up answers with an access token, and the sign-in
//!   takes that token (`{accesstoken}` in the `login` body, from the `keep` after the
//!   `firstuser` line) and answers the session's token.
//! - A sign-in that refuses with a pending token until the user accepts the terms: the `keep`
//!   after the first `firstuser` line keeps the field of the 403 answer, a `GET` gives the
//!   terms' signature, and the acceptance takes both. The `login` line then gives the session.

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

fn answer(s: &mut TcpStream, status: &str, body: &str) {
    let _ = s.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
}

fn field(body: &str, k: &str) -> String {
    hydo_drive::net::json_field(body, k).unwrap_or_default()
}

#[derive(Default)]
struct App {
    /// access tokens of the accounts without a password
    tokens: Vec<String>,
    /// whether the administrator accepted the terms, and the pending token it was given
    accepted: bool,
    pending: Option<String>,
    items: HashMap<String, String>,
}

/// One server for both apps: `/a/...` signs up with a token, `/b/...` asks for the terms.
fn app(log: Arc<Mutex<Vec<String>>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut st = App::default();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let mut w = first.split(' ');
            let method = w.next().unwrap_or("").to_string();
            let path = w.next().unwrap_or("").to_string();
            log.lock().unwrap().push(format!("{method} {path}"));
            let bearer = hs
                .iter()
                .find(|(k, _)| k == "authorization")
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            match (method.as_str(), path.as_str()) {
                ("POST", "/a/user") => {
                    let t = format!("acc-{}", st.tokens.len() + 1);
                    st.tokens.push(t.clone());
                    answer(
                        &mut s,
                        "201 Created",
                        &format!("{{\"accessToken\":\"{t}\",\"authToken\":\"jwt-{t}\"}}"),
                    );
                }
                ("POST", "/a/auth/anonymous") => {
                    let t = field(&body, "accessToken");
                    if st.tokens.contains(&t) {
                        answer(&mut s, "200 OK", &format!("{{\"authToken\":\"jwt-{t}\"}}"));
                    } else {
                        answer(&mut s, "403 Forbidden", "{}");
                    }
                }
                ("POST", "/b/access-tokens") => {
                    if field(&body, "password") != "pw-1" {
                        answer(&mut s, "401 Unauthorized", "{}");
                    } else if !st.accepted {
                        let p = format!("pend-{}", log.lock().unwrap().len());
                        st.pending = Some(p.clone());
                        answer(
                            &mut s,
                            "403 Forbidden",
                            &format!("{{\"code\":\"E_FORBIDDEN\",\"pendingToken\":\"{p}\",\"message\":\"Terms acceptance required\"}}"),
                        );
                    } else {
                        answer(&mut s, "200 OK", "{\"item\":\"session-b-1\"}");
                    }
                }
                ("GET", "/b/terms") => {
                    answer(&mut s, "200 OK", "{\"item\":{\"signature\":\"sig-9\"}}");
                }
                ("POST", "/b/access-tokens/accept-terms") => {
                    if st.pending.as_deref() == Some(field(&body, "pendingToken").as_str())
                        && field(&body, "signature") == "sig-9"
                    {
                        st.accepted = true;
                        st.pending = None;
                        answer(&mut s, "200 OK", "{\"item\":\"session-b-1\"}");
                    } else {
                        answer(&mut s, "401 Unauthorized", "{}");
                    }
                }
                (_, p)
                    if p.starts_with("/a/items") && !bearer.starts_with("Bearer jwt-acc-")
                        || p.starts_with("/b/items") && bearer != "Bearer session-b-1" =>
                {
                    answer(&mut s, "401 Unauthorized", "{}")
                }
                ("POST", p) if p.ends_with("/items") => {
                    let id = format!("i{}", st.items.len() + 1);
                    st.items.insert(id.clone(), field(&body, "name"));
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"item\":{{\"id\":\"{id}\"}}}}"),
                    );
                }
                ("GET", p) if p.contains("/items/") => {
                    let id = p.rsplit('/').next().unwrap_or("");
                    match st.items.get(id) {
                        Some(n) => answer(
                            &mut s,
                            "200 OK",
                            &format!("{{\"item\":{{\"name\":\"{n}\"}}}}"),
                        ),
                        None => answer(&mut s, "404 Not Found", "{}"),
                    }
                }
                _ => answer(&mut s, "404 Not Found", "{}"),
            }
        }
    });
    a
}

#[test]
fn a_token_account_and_a_pending_step() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-token-pending-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = app(log.clone());
    let plan = format!(
        "resource r0 http {a}\n\
         \x20 firstuser POST /a/user {{}}\n\
         \x20 keep accesstoken accessToken\n\
         \x20 login POST /a/auth/anonymous {{\"accessToken\":\"{{accesstoken}}\"}}\n\
         \x20 token auto\n\
         \x20 write POST /a/items {{\"name\":\"{{v}}\"}}\n\
         \x20 sid json item.id\n\
         \x20 read /a/items/{{sid}}\n\
         resource r1 http {a}\n\
         \x20 firstuser POST /b/access-tokens {{\"emailOrUsername\":\"hydo-drive\",\"password\":\"pw-1\"}}\n\
         \x20 keep pendingtoken pendingToken\n\
         \x20 firstuser GET /b/terms\n\
         \x20 keep signature item.signature\n\
         \x20 firstuser POST /b/access-tokens/accept-terms {{\"pendingToken\":\"{{pendingtoken}}\",\"signature\":\"{{signature}}\"}}\n\
         \x20 login POST /b/access-tokens {{\"emailOrUsername\":\"hydo-drive\",\"password\":\"pw-1\"}}\n\
         \x20 token json item\n\
         \x20 write POST /b/items {{\"name\":\"{{v}}\"}}\n\
         \x20 sid json item.id\n\
         \x20 read /b/items/{{sid}}\n"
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
    assert!(out.contains("r1 takes a write and shows it"), "{out}");
    let seen = log.lock().unwrap().clone();
    assert_eq!(
        seen[..2],
        ["POST /a/user", "POST /a/auth/anonymous"],
        "{seen:?}"
    );
    let b: Vec<&String> = seen.iter().filter(|x| x.contains(" /b/")).collect();
    assert_eq!(
        b[..4],
        [
            "POST /b/access-tokens",
            "GET /b/terms",
            "POST /b/access-tokens/accept-terms",
            "POST /b/access-tokens",
        ],
        "{seen:?}"
    );
    // a later write signs in again with the kept access token after a lost session
    let _ = std::fs::remove_file(dir.join("state").join("r0.session"));
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let c = hydo_drive::main_with(&["write".to_string()], &mut o, &mut e);
    assert_eq!(c, 0, "{}", String::from_utf8_lossy(&e));
    let seen = log.lock().unwrap().clone();
    assert_eq!(
        seen.iter().filter(|x| *x == "POST /a/user").count(),
        1,
        "{seen:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
