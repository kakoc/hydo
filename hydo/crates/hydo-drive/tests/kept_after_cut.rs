//! Milestone 521: a value of a `keep` line survives a power cut without `test.first_records`.
//!
//! `init` keeps a setup's answer field (`keep question data.id`) in the state folder and in
//! `$HYDO_OUTCOMES`. Without `test.first_records: true` the run's `$HYDO_OUTCOMES` starts empty,
//! and the recovery boot after a power cut has no state folder (it is in `/tmp`), so before this
//! milestone a later line's `{question}` was empty there, the app answered 400, and hydo reported
//! the system's failure after every power cut (campaign T, a question-and-answer app). Now the
//! workload's first command writes the kept names into the run's `$HYDO_OUTCOMES`, which a power
//! cut carries, and a run whose file already has them writes nothing. After a cut that came before
//! that command, the check sends the setup request again for a name that no file has.

use hydo_drive::ops::missing_var_lines;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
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

/// An app whose comments belong to a question: a comment that names no question it has is
/// refused with 400, as the app of campaign T did.
fn app() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut questions = 0;
        let mut comments: HashMap<String, String> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, _, body) = read_request(&mut s);
            let mut w = first.split(' ');
            let method = w.next().unwrap_or("").to_string();
            let path = w.next().unwrap_or("").to_string();
            match (method.as_str(), path.as_str()) {
                ("POST", "/api/question") => {
                    questions += 1;
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"data\":{{\"id\":\"q{questions}\"}}}}"),
                        "",
                    );
                }
                ("POST", "/api/comment") => {
                    let q = field(&body, "question_id");
                    let n: usize = q
                        .strip_prefix('q')
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0);
                    if n == 0 || n > questions {
                        answer(
                            &mut s,
                            "400 Bad Request",
                            "{\"msg\":\"Object not found\"}",
                            "",
                        );
                        continue;
                    }
                    let id = format!("c{}", comments.len() + 1);
                    comments.insert(id.clone(), field(&body, "text"));
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"data\":{{\"id\":\"{id}\"}}}}"),
                        "",
                    );
                }
                ("GET", p) if p.starts_with("/api/comment/") => {
                    match comments.get(&p["/api/comment/".len()..]) {
                        Some(t) => answer(
                            &mut s,
                            "200 OK",
                            &format!("{{\"data\":{{\"text\":\"{t}\"}}}}"),
                            "",
                        ),
                        None => answer(&mut s, "404 Not Found", "{}", ""),
                    }
                }
                _ => answer(&mut s, "404 Not Found", "{}", ""),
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
fn the_missing_lines() {
    // the state folder's names that the outcomes lack, or have with another value
    assert_eq!(
        missing_var_lines("question\tq1\n", ""),
        ["@question~q1 var"]
    );
    assert!(missing_var_lines("question\tq1\n", "@question~q1 var\nr1-5 ack\n").is_empty());
    assert_eq!(
        missing_var_lines("question\tq1\nquestion\tq2\n", "@question~q1 var\n"),
        ["@question~q2 var"]
    );
    // a value with a space or a `~` is written as hydo-drive writes it
    assert_eq!(missing_var_lines("t\ta b~c\n", ""), ["@t~a%20b%7Ec var"]);
    assert!(missing_var_lines("t\ta b~c\n", "@t~a%20b%7Ec var\n").is_empty());
    assert!(missing_var_lines("", "").is_empty());
}

#[test]
fn a_kept_value_survives_a_power_cut_without_first_records() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-kept-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = app();
    let plan = format!(
        "resource r1 http {a}\n\
         \x20 setup POST /api/question {{\"title\":\"hydo\"}}\n\
         \x20 keep question data.id\n\
         \x20 write POST /api/comment {{\"question_id\":\"{{question}}\",\"text\":\"{{v}}\"}}\n\
         \x20 sid json data.id\n\
         \x20 read /api/comment/{{sid}}\n"
    );
    std::fs::write(dir.join("plan.conf"), &plan).unwrap();
    let state = dir.join("state");
    let outcomes = dir.join("outcomes");
    std::env::set_var("HYDO_DRIVE_CONF", dir.join("plan.conf"));
    std::env::set_var("HYDO_DRIVE_STATE", &state);
    std::env::set_var("HYDO_HIST_OUT", dir.join("hist"));
    std::env::set_var("HYDO_OUTCOMES", &outcomes);
    std::env::set_var("HYDO_ACKED", dir.join("acked"));
    // provisioning: init keeps the question's id
    let (c, out) = run(&["init"]);
    assert_eq!(c, 0, "{out}");
    let o = std::fs::read_to_string(&outcomes).unwrap();
    assert!(o.contains("@question~q1 var"), "{o}");
    // the run starts with an empty $HYDO_OUTCOMES (no test.first_records)
    std::fs::write(&outcomes, "").unwrap();
    std::env::set_var("HYDO_CMD_ID", "7");
    let (c, out) = run(&["write"]);
    assert_eq!(c, 0, "{out}");
    let o = std::fs::read_to_string(&outcomes).unwrap();
    assert_eq!(o.lines().next(), Some("@question~q1 var"), "{o}");
    assert_eq!(o.matches("@question~").count(), 1, "{o}");
    // a second command of the workload writes it no second time
    std::env::set_var("HYDO_CMD_ID", "8");
    let (c, out) = run(&["write"]);
    assert_eq!(c, 0, "{out}");
    let o = std::fs::read_to_string(&outcomes).unwrap();
    assert_eq!(o.matches("@question~").count(), 1, "{o}");
    // the power cut: the recovery boot has no state folder, and the outcomes hydo carries
    std::fs::remove_dir_all(&state).unwrap();
    let (c, out) = run(&["serves"]);
    assert_eq!(c, 0, "{out}");
    // a power cut before the workload's first command: no file has the kept name. The check
    // sends the setup request once more and keeps the new value (before Milestone 521 its write
    // was answered 400)
    let _ = std::fs::remove_dir_all(&state);
    std::fs::write(&outcomes, "").unwrap();
    let (c, out) = run(&["serves"]);
    assert_eq!(c, 0, "{out}");
    let o = std::fs::read_to_string(&outcomes).unwrap();
    assert!(o.contains("@question~q2 var"), "{o}");
    // with the name in a file, no setup request is sent again
    let (c, out) = run(&["serves"]);
    assert_eq!(c, 0, "{out}");
    let o = std::fs::read_to_string(&outcomes).unwrap();
    assert!(!o.contains("@question~q3"), "{o}");
    let _ = std::fs::remove_dir_all(&dir);
}
