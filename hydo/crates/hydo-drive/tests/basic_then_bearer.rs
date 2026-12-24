//! Milestone 550 (tentative number): an API that signs in by basic authentication and then
//! takes a bearer token (SFTPGo: `GET /api/v2/token` with basic authentication answers
//! `access_token`, and every other `/api/v2/*` request takes `Authorization: Bearer`). The plan's
//! `header Authorization: Basic ...` goes with the sign-in, and the session's bearer token takes
//! its place in every other request: before, both went as `Authorization`, and the server
//! refused the write.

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

/// `admin:pw` by basic authentication is `YWRtaW46cHc=`.
const BASIC: &str = "Basic YWRtaW46cHc=";

fn app(log: Arc<Mutex<Vec<String>>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut files: Vec<(String, String)> = Vec::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let mut w = first.split(' ');
            let method = w.next().unwrap_or("").to_string();
            let path = w.next().unwrap_or("").to_string();
            let auth: Vec<&str> = hs
                .iter()
                .filter(|(k, _)| k == "authorization")
                .map(|(_, v)| v.as_str())
                .collect();
            log.lock()
                .unwrap()
                .push(format!("{method} {path} {}", auth.join(" + ")));
            if path == "/api/v2/token" {
                if auth == [BASIC] {
                    answer(
                        &mut s,
                        "200 OK",
                        "{\"access_token\":\"jwt-1\",\"expires_at\":\"x\"}",
                    );
                } else {
                    answer(
                        &mut s,
                        "401 Unauthorized",
                        "{\"error\":\"bad credentials\"}",
                    );
                }
                continue;
            }
            if auth != ["Bearer jwt-1"] {
                answer(&mut s, "401 Unauthorized", "{\"error\":\"no token found\"}");
                continue;
            }
            match method.as_str() {
                "POST" => {
                    let id = format!("f{}", files.len() + 1);
                    files.push((id.clone(), body));
                    answer(&mut s, "201 Created", &format!("{{\"name\":\"{id}\"}}"));
                }
                "GET" => {
                    let id = path.rsplit('/').next().unwrap_or("");
                    match files.iter().find(|(k, _)| k == id) {
                        Some((_, b)) => answer(&mut s, "200 OK", b),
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
fn basic_for_the_sign_in_then_the_bearer_token() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-basic-bearer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = app(log.clone());
    let plan = format!(
        "resource r0 http {a}\n\
         \x20 header Authorization: {BASIC}\n\
         \x20 header Content-Type: application/json\n\
         \x20 login GET /api/v2/token\n\
         \x20 token json access_token\n\
         \x20 write POST /api/v2/folders {{\"name\":\"{{v}}\"}}\n\
         \x20 sid json name\n\
         \x20 read /api/v2/folders/{{sid}}\n"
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
    assert!(
        seen.contains(&format!("GET /api/v2/token {BASIC}")),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .filter(|x| x.starts_with("POST ") || x.starts_with("GET /api/v2/folders"))
            .all(|x| x.ends_with(" Bearer jwt-1")),
        "{seen:?}"
    );
    // a kept session goes the same way
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let c = hydo_drive::main_with(&["write".to_string()], &mut o, &mut e);
    assert_eq!(c, 0, "{}", String::from_utf8_lossy(&e));
    assert!(log
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .ends_with(" Bearer jwt-1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_header_takes_the_place_of_the_plans() {
    let h = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    let plan = h(&[
        ("Authorization", BASIC),
        ("Content-Type", "application/json"),
        ("Cookie", "lang=en"),
    ]);
    let got = h(&[("authorization", "Bearer t"), ("Cookie", "sid=1")]);
    assert_eq!(
        hydo_drive::with_session(&plan, &got),
        h(&[
            ("Content-Type", "application/json"),
            ("Cookie", "lang=en; sid=1"),
            ("authorization", "Bearer t"),
        ])
    );
    // headers of other names are kept, and a plan without the name gets the session's
    let got = h(&[("X-Auth-Token", "t")]);
    assert_eq!(
        hydo_drive::with_session(&h(&[("Authorization", BASIC)]), &got),
        h(&[("Authorization", BASIC), ("X-Auth-Token", "t")])
    );
    assert_eq!(
        hydo_drive::with_session(&[], &h(&[("Cookie", "sid=1")])),
        h(&[("Cookie", "sid=1")])
    );
}
