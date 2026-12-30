//! Milestone 566 (tentative number): the retry tester against scripted APIs: a key that stays
//! locked after a lost answer (409 for good), a key whose first answer is replayed, an event id
//! whose retry answers "already exists" while the event's work never happened, and an API that
//! ignores the key and makes a second record.

use hydo_drive::plan::Plan;
use hydo_drive::retry::{classify, says_already, Said};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

fn read_request(s: &mut TcpStream) -> (String, Vec<(String, String)>, Vec<u8>) {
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
                let hs = head
                    .lines()
                    .skip(1)
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                    .collect();
                return (first, hs, buf[h + 4..h + 4 + len].to_vec());
            }
        }
    }
    (String::new(), Vec::new(), Vec::new())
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// a key whose first request lost its answer stays locked: 409 for good (Pretix's finding)
    Locked,
    /// a key's first answer is stored and replayed
    Replay,
    /// the id in the body is unique: a copy answers 409 "already exists"; the work of the first
    /// never happens when its answer was lost (Svix's finding)
    DupNoWork,
    /// the key is ignored: each request makes a record
    Ignore,
    /// a key whose request lost its answer answers 500 for good, while new keys work (Svix's
    /// idempotency lock after Redis was killed)
    Stuck,
}

#[derive(Default)]
struct Shop {
    /// (key or id, value)
    orders: Vec<(String, String)>,
    /// keys whose request lost its answer
    lost: Vec<String>,
    /// replayed answers by key
    answers: BTreeMap<String, String>,
    /// the items whose work ran
    worked: Vec<String>,
    /// the first request of these items loses its answer (a fault)
    cut: Vec<String>,
    keys_seen: Vec<String>,
}

fn shop(st: Arc<Mutex<Shop>>, mode: Mode) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let st = st.clone();
            thread::spawn(move || {
                let (first, hs, body) = read_request(&mut s);
                let body = String::from_utf8_lossy(&body).to_string();
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                let m = first.split(' ').next().unwrap_or("").to_string();
                let key = hs
                    .iter()
                    .find(|(k, _)| k == "x-idempotency-key")
                    .map(|(_, v)| v.clone());
                let id = body
                    .split("\"id\":\"")
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .unwrap_or("")
                    .to_string();
                let v = format!("hydo-{id}");
                match (m.as_str(), path.as_str()) {
                    ("POST", "/orders") => {
                        let mut b = st.lock().unwrap();
                        if let Some(k) = &key {
                            b.keys_seen.push(k.clone());
                        }
                        let k = key.clone().unwrap_or_else(|| id.clone());
                        let cut = b.cut.contains(&id) && !b.lost.contains(&k);
                        match mode {
                            Mode::Locked if b.lost.contains(&k) => answer(
                                &mut s,
                                "409 Conflict",
                                r#"{"detail": "Concurrent request with idempotency key."}"#,
                            ),
                            Mode::Replay if b.answers.contains_key(&k) => {
                                let a = b.answers[&k].clone();
                                answer(&mut s, "201 Created", &a);
                            }
                            Mode::Stuck if b.lost.contains(&k) => {
                                answer(&mut s, "500 Internal Server Error", "")
                            }
                            Mode::DupNoWork if b.orders.iter().any(|o| o.0 == k) => answer(
                                &mut s,
                                "409 Conflict",
                                r#"{"code":"conflict","detail":"An entity with this `eventId` already exists"}"#,
                            ),
                            _ => {
                                b.orders.push((k.clone(), v.clone()));
                                let n = b.orders.len();
                                let a = format!("{{\"code\":\"o{n}\",\"id\":\"{id}\"}}");
                                b.answers.insert(k.clone(), a.clone());
                                if cut {
                                    // the answer is lost: no work, the key stays as it is
                                    b.lost.push(k);
                                    drop(b);
                                    thread::sleep(Duration::from_millis(900));
                                    return;
                                }
                                b.worked.push(id.clone());
                                answer(&mut s, "201 Created", &a);
                            }
                        }
                    }
                    ("GET", p) if p.starts_with("/orders?id=") => {
                        let b = st.lock().unwrap();
                        let want = &p["/orders?id=".len()..];
                        let found: Vec<String> = b
                            .orders
                            .iter()
                            .filter(|o| o.1 == format!("hydo-{want}"))
                            .filter(|_| {
                                mode != Mode::DupNoWork || b.worked.iter().any(|w| w == want)
                            })
                            .map(|o| format!("{{\"v\":\"{}\"}}", o.1))
                            .collect();
                        answer(
                            &mut s,
                            "200 OK",
                            &format!(
                                "{{\"count\":{},\"results\":[{}]}}",
                                found.len(),
                                found.join(",")
                            ),
                        );
                    }
                    _ => answer(&mut s, "400 Bad Request", "{}"),
                }
            });
        }
    });
    a
}

struct Run {
    hist: String,
    out: String,
}

fn drive(mode: Mode, plan_extra: &str, tag: &str) -> (Run, Arc<Mutex<Shop>>) {
    let dir = std::env::temp_dir().join(format!("hydo-drive-retry-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let st = Arc::new(Mutex::new(Shop {
        cut: vec!["r0-2".into(), "r0-3".into()],
        ..Shop::default()
    }));
    let a = shop(st.clone(), mode);
    let conf = dir.join("plan");
    std::fs::write(
        &conf,
        format!(
            "settle 1\nresource r0 http {a}\n  write POST /orders {{\"id\":\"{{id}}\"}}\n  sid json code\n  read /orders?id={{id}}\n{plan_extra}"
        ),
    )
    .unwrap();
    let hist = dir.join("hist");
    let outc = dir.join("outcomes");
    let env = [
        ("HYDO_DRIVE_CONF", conf.to_string_lossy().to_string()),
        (
            "HYDO_DRIVE_STATE",
            dir.join("state").to_string_lossy().to_string(),
        ),
        ("HYDO_HIST_OUT", hist.to_string_lossy().to_string()),
        ("HYDO_OUTCOMES", outc.to_string_lossy().to_string()),
        (
            "HYDO_ACKED",
            dir.join("acked").to_string_lossy().to_string(),
        ),
        ("HYDO_DRIVE_TIMEOUT_MS", "400".into()),
    ];
    for (k, v) in &env {
        std::env::set_var(k, v);
    }
    let run = |args: &[&str]| {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut o = Vec::new();
        let mut e = Vec::new();
        let c = hydo_drive::main_with(&a, &mut o, &mut e);
        (c, String::from_utf8_lossy(&o).to_string())
    };
    let mut out = String::new();
    for id in ["1", "2", "3", "4"] {
        std::env::set_var("HYDO_SEED", id);
        std::env::set_var("HYDO_CMD_ID", id);
        out.push_str(&run(&["write"]).1);
    }
    let (c, o) = run(&["readback"]);
    assert_eq!(c, 0, "{o}");
    out.push_str(&o);
    (
        Run {
            hist: std::fs::read_to_string(&hist).unwrap_or_default(),
            out,
        },
        st,
    )
}

/// The tests share the process's environment, so they run one after another.
static ONE: Mutex<()> = Mutex::new(());

#[test]
fn a_key_that_stays_locked_breaks_the_retry_answers() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (r, st) = drive(
        Mode::Locked,
        "  idempotency header X-Idempotency-Key\n  retry 3\n  effects /orders?id={id} count\n",
        "locked",
    );
    // every write sent its id as the key
    assert!(st.lock().unwrap().keys_seen.iter().any(|k| k == "r0-1"));
    assert!(
        r.out.contains("r0-2 unknown") && r.out.contains("r0-3 unknown"),
        "{}",
        r.out
    );
    assert!(
        r.hist.contains("\"id\":\"drive.r0.retry_answers\"") && r.hist.contains("\"ok\":false"),
        "{}",
        r.hist
    );
    assert!(
        r.out.contains("r0-2 (a write without a clear answer) answered 409 {\"detail\": \"Concurrent request with idempotency key.\"} to each of"),
        "{}",
        r.out
    );
    // the retries are sends of the same ids, without an answer
    assert!(
        r.hist.contains(" invoke ")
            && r.hist.contains(" info ")
            && r.hist.contains(" send r0 r0-2"),
        "{}",
        r.hist
    );
}

#[test]
fn a_replayed_answer_holds_and_counts_one_effect() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (r, st) = drive(
        Mode::Replay,
        "  idempotency header X-Idempotency-Key\n  retry 3 1\n  effects /orders?id={id} count\n",
        "replay",
    );
    assert!(
        r.hist.contains("\"id\":\"drive.r0.retry_answers\"") && r.hist.contains("\"ok\":true"),
        "{}",
        r.hist
    );
    // one record per key, and the read-back's counts
    assert_eq!(st.lock().unwrap().orders.len(), 4);
    assert!(
        r.hist.contains("r0-2;o=r0-2;s=ok;f=1") || r.hist.contains("r0-2;o=o2;s=ok;f=1"),
        "{}",
        r.hist
    );
    assert!(!r.hist.contains("f=2"), "{}", r.hist);
    // the lost answers are acknowledged by their retries, with the replayed system id
    assert!(
        r.hist.contains(" ok ") && r.hist.contains("send r0 r0-2;o=o2"),
        "{}",
        r.hist
    );
}

#[test]
fn an_already_there_answer_acknowledges_and_the_read_back_finds_no_work() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (r, _) = drive(Mode::DupNoWork, "  retry 3\n  sid client\n", "dup");
    // the retry's 409 says "already exists": the write is acknowledged, and its work is missing
    assert!(
        r.out
            .contains("r0-2 (system id r0-2) was acknowledged and is not there"),
        "{}",
        r.out
    );
    assert!(r.hist.contains("\"ok\":true"), "{}", r.hist);
}

#[test]
fn an_api_that_ignores_the_key_makes_two_effects() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (r, st) = drive(
        Mode::Ignore,
        "  idempotency header X-Idempotency-Key\n  retry 3\n  effects /orders?id={id} count\n",
        "ignore",
    );
    assert_eq!(st.lock().unwrap().orders.len(), 6);
    assert!(
        r.hist.contains("r0-2;o=o5;s=ok;f=2") || r.hist.contains(";s=ok;f=2"),
        "{}",
        r.hist
    );
}

#[test]
fn the_answers_a_retry_reads() {
    let p = Plan::parse(
        "resource r0 http a:1\n  write POST /x {\"id\":\"{id}\"}\n  sid json id\n  read /x/{sid}\n  idempotency header Idempotency-Key\n  retry 30 4\n  dup 422\n  effects /x?id={id} meta.total\n",
    )
    .unwrap();
    let r = &p.resources[0];
    assert_eq!(r.idem_header.as_deref(), Some("Idempotency-Key"));
    let x = r.retry.as_ref().unwrap();
    assert_eq!(
        (x.window_s, x.acked_every, x.dup.clone()),
        (30, 4, vec![422])
    );
    assert_eq!(r.effects.as_ref().unwrap().field, "meta.total");
    let ans = |st: u16, body: &str| {
        let raw = format!(
            "HTTP/1.1 {st} X\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        hydo_drive::net::http_parse(raw.as_bytes(), true).unwrap()
    };
    assert_eq!(
        classify(r, "r0-1", &ans(201, r#"{"id":"7"}"#)),
        Said::Done(Some("7".into()))
    );
    assert_eq!(
        classify(r, "r0-1", &ans(200, r#"{"success":false}"#)),
        Said::Refused
    );
    assert_eq!(
        classify(r, "r0-1", &ans(422, r#"{"error":"x"}"#)),
        Said::Dup(None)
    );
    assert_eq!(
        classify(
            r,
            "r0-1",
            &ans(
                409,
                r#"{"detail":"An entity with this eventId already exists"}"#
            )
        ),
        Said::Dup(None)
    );
    assert_eq!(
        classify(r, "r0-1", &ans(409, r#"{"detail":"Concurrent request"}"#)),
        Said::Later
    );
    assert_eq!(classify(r, "r0-1", &ans(429, "")), Said::Later);
    assert_eq!(classify(r, "r0-1", &ans(503, "")), Said::Failed);
    assert_eq!(classify(r, "r0-1", &ans(400, "bad")), Said::Refused);
    assert!(says_already("Duplicate key") && !says_already("in progress"));
    for (bad, says) in [
        (
            "resource r0 http a:1\n  write POST /x {}\n  read /x\n  dup 409\n",
            "follows a `retry`",
        ),
        (
            "resource r0 http a:1\n  write POST /x {}\n  read /x\n  retry 0\n",
            "retry <seconds>",
        ),
        (
            "resource r0 http a:1\n  write POST /x {}\n  read /x\n  retry 5\n  dup 500\n",
            "dup <4xx",
        ),
        (
            "resource r0 http a:1\n  write POST /x {}\n  read /x\n  effects /x n\n",
            "add a `retry` line",
        ),
        (
            "resource r0 http a:1\n  write POST /x {}\n  read /x\n  idempotency key X\n",
            "idempotency header",
        ),
        (
            "resource r0 redis a:1\n  retry 5\n",
            "lines of an HTTP resource",
        ),
    ] {
        let e = Plan::parse(bad).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

#[test]
fn a_key_that_fails_for_good_breaks_the_retry_answers() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (r, _) = drive(
        Mode::Stuck,
        "  idempotency header X-Idempotency-Key\n  retry 3\n  effects /orders?id={id} count\n",
        "stuck",
    );
    assert!(
        r.out
            .contains("r0-2 (a write without a clear answer) answered 500 to each of")
            && r.out.contains("after the faults (1 effects)"),
        "{}",
        r.out
    );
    assert!(r.out.contains("the last answers: 500 x2"), "{}", r.out);
    assert!(r.hist.contains("\"ok\":false"), "{}", r.hist);
}
