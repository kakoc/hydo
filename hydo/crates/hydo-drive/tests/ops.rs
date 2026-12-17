//! The operations of Milestone 429 (tentative number) against a scripted API: kept names, a
//! list with its count, a partial update with an aggregate against its children, jobs followed
//! to their end, and a documented loss.

use hydo_drive::json;
use hydo_drive::plan::Plan;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

#[test]
fn the_json_reader() {
    let v = json::parse(r#"{"data":[{"id":7,"v":"hydo-r1-7","n":null},{"id":"xé\"y"}],"meta":{"total_count":"12"},"ok":true}"#).unwrap();
    assert_eq!(v.at("data.0.id").and_then(json::Value::word), Some("7"));
    assert_eq!(v.at("data.1.id").and_then(json::Value::word), Some("xé\"y"));
    assert_eq!(
        v.at("meta.total_count").and_then(json::Value::as_i64),
        Some(12)
    );
    assert_eq!(v.at("data").and_then(json::Value::len), Some(2));
    assert_eq!(v.at(".").and_then(json::Value::len), Some(3));
    assert!(v.at("data.2").is_none());
    let mut w = BTreeSet::new();
    v.words(&mut w);
    assert!(w.contains("hydo-r1-7") && w.contains("7") && !w.contains("hydo-r1"));
    assert!(json::parse("[1, 2").is_none());
    assert!(json::parse("{} x").is_none());
    assert_eq!(json::parse(" [] ").and_then(|v| v.len()), Some(0));
}

#[test]
fn the_new_plan_lines() {
    let p = Plan::parse(
        "resource r0 http a:1\n  setup POST /boards {\"name\":\"b\"}\n  keep board id\n  write POST /boards/{board}/cards {\"t\":\"{v}\"}\n  sid json id\n  read /cards/{sid}\n  list /boards/{board}/cards\n  count total\n  patch PUT /boards/{board} {\"name\":\"{v}\"}\n  aggregate /boards/{board} card_count\n  children /boards/{board}/cards cards\n  job POST /jobs {\"item\":\"{id}\"} # a comment stays\n  jid json job\n  status /jobs/{jid}\n  done state done failed\n  ends 90\n  documented cut,power-loss the store syncs once a second\n",
    )
    .unwrap();
    let r = &p.resources[0];
    assert_eq!(
        r.setup[0].keep,
        vec![("board".to_string(), "id".to_string())]
    );
    assert_eq!(r.list.as_ref().unwrap().count.as_deref(), Some("total"));
    assert_eq!(r.patch.as_ref().unwrap().method, "PUT");
    let a = r.aggregate.as_ref().unwrap();
    assert_eq!(
        (a.path.as_str(), a.field.as_str()),
        ("/boards/{board}", "card_count")
    );
    assert_eq!(
        a.children,
        Some(("/boards/{board}/cards".into(), "cards".into()))
    );
    let j = r.job.as_ref().unwrap();
    assert_eq!(j.req.body, "{\"item\":\"{id}\"} # a comment stays");
    assert_eq!(j.done, vec!["done", "failed"]);
    assert_eq!(j.ends_s, 90);
    let d = r.documented.as_ref().unwrap();
    assert_eq!(d.faults, vec!["cut", "power-loss"]);
    assert_eq!(d.reason, "the store syncs once a second");
    for (bad, says) in [
        ("resource r0 http a:1\n  keep x id\n  write POST /x {}\n  read /x\n", "follows a `setup`"),
        ("resource r0 http a:1\n  setup POST /x {}\n  keep id id\n  write POST /x {}\n  read /x\n", "not id"),
        ("resource r0 http a:1\n  count total\n  write POST /x {}\n  read /x\n", "follows a `list`"),
        ("resource r0 http a:1\n  write POST /x {}\n  read /x\n  aggregate /x n\n", "needs its `children`"),
        ("resource r0 http a:1\n  write POST /x {}\n  read /x\n  job POST /j {}\n", "`jid`, `status` and `done`"),
        ("resource r0 http a:1\n  write POST /x {}\n  read /x\n  documented crash it says so\n", "documented cut|power-loss"),
        ("resource r0 redis a:1\n  list /x\n", "lines of an HTTP resource"),
    ] {
        let e = Plan::parse(bad).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

fn read_request(s: &mut TcpStream) -> (String, Vec<u8>) {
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
                return (first, buf[h + 4..h + 4 + len].to_vec());
            }
        }
    }
    (String::new(), Vec::new())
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

#[derive(Default)]
struct Board {
    cards: Vec<(String, String)>,
    count: i64,
    header: String,
    jobs: Vec<String>,
    /// the list leaves out the card of r0-3 (a stale cache)
    stale: bool,
    /// jobs stay running
    stuck: bool,
}

/// A board with cards: POST /boards, POST /boards/b1/cards, GET /cards/<id>, GET /boards/b1
/// (with its card_count), GET /boards/b1/cards (the list, with `total`), PUT /boards/b1, and
/// jobs at POST /jobs and GET /jobs/<id>.
fn board(st: Arc<Mutex<Board>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, body) = read_request(&mut s);
            let body = String::from_utf8_lossy(&body).to_string();
            let mut b = st.lock().unwrap();
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            let m = first.split(' ').next().unwrap_or("").to_string();
            match (m.as_str(), path.as_str()) {
                ("POST", "/boards") => answer(&mut s, "201 Created", r#"{"id":"b1"}"#),
                ("POST", "/boards/b1/cards") => {
                    let v = json::parse(&body)
                        .and_then(|j| j.at("t").and_then(json::Value::word).map(str::to_string))
                        .unwrap_or_default();
                    let id = format!("c{}", b.cards.len() + 1);
                    b.cards.push((id.clone(), v));
                    b.count += 1;
                    answer(&mut s, "201 Created", &format!("{{\"id\":\"{id}\"}}"));
                }
                ("PUT", "/boards/b1") => {
                    b.header = body;
                    answer(&mut s, "200 OK", "{}");
                }
                ("GET", "/boards/b1") => answer(
                    &mut s,
                    "200 OK",
                    &format!("{{\"id\":\"b1\",\"card_count\":{}}}", b.count),
                ),
                ("GET", "/boards/b1/cards") => {
                    let shown: Vec<&(String, String)> = b
                        .cards
                        .iter()
                        .filter(|c| !(b.stale && c.1 == "hydo-r0-3"))
                        .collect();
                    let n = shown.len();
                    let list: Vec<String> = shown
                        .iter()
                        .map(|(i, v)| format!("{{\"id\":\"{i}\",\"t\":\"{v}\"}}"))
                        .collect();
                    answer(
                        &mut s,
                        "200 OK",
                        &format!("{{\"total\":{n},\"cards\":[{}]}}", list.join(",")),
                    );
                }
                ("POST", "/jobs") => {
                    let id = format!("j{}", b.jobs.len() + 1);
                    let state = if b.stuck { "running" } else { "done" };
                    b.jobs.push(state.into());
                    answer(&mut s, "202 Accepted", &format!("{{\"job\":\"{id}\"}}"));
                }
                ("GET", p) if p.starts_with("/jobs/j") => {
                    let k: usize = p[7..].parse().unwrap_or(0);
                    match b.jobs.get(k.wrapping_sub(1)) {
                        Some(st) => answer(&mut s, "200 OK", &format!("{{\"state\":\"{st}\"}}")),
                        None => answer(&mut s, "404 Not Found", "{}"),
                    }
                }
                ("GET", p) if p.starts_with("/cards/") => {
                    match b.cards.iter().find(|(i, _)| *i == p[7..]) {
                        Some((i, v)) => answer(
                            &mut s,
                            "200 OK",
                            &format!("{{\"id\":\"{i}\",\"t\":\"{v}\"}}"),
                        ),
                        None => answer(&mut s, "404 Not Found", "{}"),
                    }
                }
                _ => answer(&mut s, "400 Bad Request", "{}"),
            }
        }
    });
    a
}

#[test]
fn lists_aggregates_jobs_and_documented_losses() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-ops-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let st = Arc::new(Mutex::new(Board::default()));
    let a = board(st.clone());
    let conf = dir.join("plan");
    std::fs::write(
        &conf,
        format!(
            "settle 1\nresource r0 http {a}\n  setup POST /boards {{\"name\":\"b\"}}\n  keep board id\n  write POST /boards/{{board}}/cards {{\"t\":\"{{v}}\"}}\n  sid json id\n  read /cards/{{sid}}\n  list /boards/{{board}}/cards\n  count total\n  patch PUT /boards/{{board}} {{\"name\":\"{{v}}\"}}\n  aggregate /boards/{{board}} card_count\n  children /boards/{{board}}/cards cards\n  job POST /jobs {{\"item\":\"{{id}}\"}}\n  jid json job\n  status /jobs/{{jid}}\n  done state done failed\n  ends 30\n  documented cut the board keeps its cards in memory\n"
        ),
    )
    .unwrap();
    let hist = dir.join("hist");
    let outc = dir.join("outcomes");
    std::env::set_var("HYDO_DRIVE_CONF", &conf);
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    std::env::set_var("HYDO_HIST_OUT", &hist);
    std::env::set_var("HYDO_OUTCOMES", &outc);
    std::env::set_var("HYDO_ACKED", dir.join("acked"));
    std::env::remove_var("HYDO_FAULTS");
    let run = |args: &[&str]| {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut o = Vec::new();
        let mut e = Vec::new();
        let c = hydo_drive::main_with(&a, &mut o, &mut e);
        (c, String::from_utf8_lossy(&o).to_string())
    };
    let (c, out) = run(&["init", "--wait", "5"]);
    assert_eq!(c, 0, "{out}");
    let o = std::fs::read_to_string(&outc).unwrap();
    // the kept parent and the aggregate's base (one trial card, counted: 1 - 1)
    assert!(
        o.contains("@board~b1 var\n") && o.contains("@agg_r0~0 var\n"),
        "{o}"
    );
    for id in ["1", "2", "3"] {
        std::env::set_var("HYDO_SEED", id);
        std::env::set_var("HYDO_CMD_ID", id);
        assert_eq!(run(&["write"]).0, 0);
    }
    let (c, out) = run(&["patch"]);
    assert_eq!(c, 0, "{out}");
    assert!(st.lock().unwrap().header.contains("hydo-r0-p3x"));
    // two children beside the two updates
    assert!(
        out.contains("child r0-c3x2: c5") || out.contains("child r0-c3x2: c6"),
        "{out}"
    );
    let (c, out) = run(&["list"]);
    assert_eq!(c, 0);
    assert!(
        out.contains("shows 3 of the 3 items acknowledged before it, count 6"),
        "{out}"
    );
    assert_eq!(run(&["job"]).0, 0);
    let (c, out) = run(&["jobs"]);
    assert_eq!(c, 0, "{out}");
    // everything holds
    let (_, out) = run(&["readback"]);
    assert!(
        out.contains("the list of r0 shows every acknowledged item (3)"),
        "{out}"
    );
    let h = std::fs::read_to_string(&hist).unwrap();
    assert!(h.contains(r#""id":"drive.r0.list_shows_acked","msg":"the list of r0 shows every acknowledged item (3)","ok":true"#), "{h}");
    assert!(
        h.contains(r#""id":"drive.r0.count_counts_acked""#) && !h.contains("\"ok\":false"),
        "{h}"
    );
    assert!(
        h.contains(r#""aggregate":"6","base":"0","children":"6""#),
        "{h}"
    );
    // a stale list
    st.lock().unwrap().stale = true;
    let _ = std::fs::remove_file(&hist);
    let (_, out) = run(&["readback"]);
    assert!(
        out.contains("the list of r0 lacks 1 of the 3 acknowledged items"),
        "{out}"
    );
    let h = std::fs::read_to_string(&hist).unwrap();
    assert!(
        h.contains(r#""details":{"missing":"r0-3"},"id":"drive.r0.list_shows_acked""#),
        "{h}"
    );
    assert!(h.contains(r#""id":"drive.r0.count_counts_acked","msg":"the count of the list of r0 is 5, and 3 acknowledged items are there","ok":true"#), "{h}");
    // a count that lost one card
    {
        let mut b = st.lock().unwrap();
        b.stale = false;
        b.count -= 1;
    }
    let _ = std::fs::remove_file(&hist);
    let (_, out) = run(&["readback"]);
    assert!(out.contains("the aggregate card_count of r0 is 5 with 6 children, and it was 0 more than the children at init"), "{out}");
    let h = std::fs::read_to_string(&hist).unwrap();
    assert!(h.contains(r#""aggregate":"5","base":"0","children":"6"},"id":"drive.r0.aggregate_matches_children""#) && h.contains("\"ok\":false"), "{h}");
    // a job that does not end
    st.lock().unwrap().stuck = true;
    std::env::set_var("HYDO_CMD_ID", "9");
    assert_eq!(run(&["job"]).0, 0);
    let (c, out) = run(&["jobs"]);
    assert_eq!(c, 1);
    assert!(
        out.contains(
            "1 of the 2 acknowledged jobs have not ended (0 unread): r0-j9 (job j3) is `running`"
        ),
        "{out}"
    );
    // a lost card: a lost write without a power cut, a documented loss with one
    st.lock().unwrap().cards.remove(1); // the trial card is the first
    let _ = std::fs::remove_file(&hist);
    let (_, out) = run(&["readback"]);
    assert!(
        out.contains("r0-1 (system id c2) was acknowledged and is not there"),
        "{out}"
    );
    assert!(std::fs::read_to_string(&hist)
        .unwrap()
        .contains("r0-1;o=c2;s=ok;f=0"));
    let faults = dir.join("faults");
    std::fs::write(&faults, "kill r0 boot=1 step=3\ncut - boot=2 step=9\n").unwrap();
    std::env::set_var("HYDO_FAULTS", &faults);
    let _ = std::fs::remove_file(&hist);
    let (_, out) = run(&["readback"]);
    assert!(out.contains("1 acknowledged items of r0 are missing after a power cut of the whole guest, a loss that the system documents: the board keeps its cards in memory"), "{out}");
    let h = std::fs::read_to_string(&hist).unwrap();
    assert!(!h.contains("f=0") && h.contains("r0-1;o=c2;s=ok "), "{h}");
    assert!(h.contains(r#""id":"drive.r0.documented_loss""#), "{h}");
    std::env::remove_var("HYDO_FAULTS");
    // Milestone 437 (tentative number): the outcomes without the system ids, as a recovery
    // boot after a power cut may get them: the items are looked for in the list by their value
    std::fs::write(&outc, "@board~b1 var\nr0-2 ack\nr0-3 ack\nr0-9 ack\n").unwrap();
    let _ = std::fs::remove_file(&hist);
    let (_, out) = run(&["readback"]);
    assert!(
        out.contains("r0-9 (system id r0-9) was acknowledged and is not there: not in the list"),
        "{out}"
    );
    assert!(
        out.contains("read back 3 of 3 items: 1 acknowledged items missing, 0 without an answer"),
        "{out}"
    );
    // a read by id that the server answers with a client error (Vaultwarden's 400 for an item
    // that does not exist) is judged by the list too
    assert!(hydo_drive::client_error("GET /api/ciphers/x: 400"));
    assert!(hydo_drive::client_error("GET /x: 422"));
    assert!(!hydo_drive::client_error("GET /x: 401"));
    assert!(!hydo_drive::client_error("GET /x: 429"));
    assert!(!hydo_drive::client_error("GET /x: 503"));
    assert!(!hydo_drive::client_error("connection refused"));
    let _ = std::fs::remove_dir_all(&dir);
}
