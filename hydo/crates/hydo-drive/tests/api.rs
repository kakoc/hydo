//! Milestone 571 (tentative number): the consistency workload (`hydo-drive api`, `api-final`)
//! against a scripted API that keeps objects with versions, with three clients at once.

use hydo_drive::api::{kept, live_kept, tok, value_in, values_in};
use hydo_drive::plan::{Plan, Version};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

#[test]
fn the_plan_lines() {
    let p = Plan::parse(
        "resource r0 http a:1\n  write POST /notes {\"title\":\"{v}\"}\n  sid json id\n  read /notes/{sid}\n  update PUT /notes/{sid} {\"title\":\"{v}\",\"version\":\"{ver}\"} # stays\n  delete /notes/{sid}\n  field title\n  version header ETag\n  consistency 4 20 2 50\n",
    )
    .unwrap();
    let a = &p.resources[0].api;
    assert_eq!(a.update.as_ref().unwrap().method, "PUT");
    assert!(a.update.as_ref().unwrap().body.ends_with("# stays"));
    assert_eq!(a.delete.as_ref().unwrap().method, "DELETE");
    assert_eq!(a.delete.as_ref().unwrap().path, "/notes/{sid}");
    assert_eq!(a.field.as_deref(), Some("title"));
    assert_eq!(a.version, Some(Version::Header("ETag".into())));
    assert_eq!((a.clients, a.ops, a.objects, a.pause_ms), (4, 20, 2, 50));
    let d = Plan::parse("resource r0 http a:1\n  write POST /n {}\n  read /n/{sid}\n").unwrap();
    assert_eq!(
        (
            d.resources[0].api.clients,
            d.resources[0].api.ops,
            d.resources[0].api.objects
        ),
        (3, 12, 3)
    );
    for (bad, says) in [
        (
            "resource r0 http a:1\n  write POST /n {}\n  read /n\n  version etag\n",
            "version json <path> | header <Name>",
        ),
        (
            "resource r0 http a:1\n  write POST /n {}\n  read /n\n  consistency 0 5\n",
            "consistency <clients 1-16>",
        ),
        (
            "resource r0 redis a:1\n  field title\n",
            "lines of an HTTP resource",
        ),
    ] {
        let e = Plan::parse(bad).unwrap_err();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

#[test]
fn values_in_answers() {
    let t = r#"{"id":7,"title":"hydo-r0-4o1-c2w3","other":"hydo-r0-4o10-c1w1"}"#;
    assert_eq!(values_in(t, "r0-4o1"), vec!["hydo-r0-4o1-c2w3"]);
    assert_eq!(
        value_in(t, "r0-4o1", None).as_deref(),
        Some("hydo-r0-4o1-c2w3")
    );
    assert_eq!(
        value_in(t, "r0-4o10", Some("other")).as_deref(),
        Some("hydo-r0-4o10-c1w1")
    );
    // two values of one object (a history in the answer): no one value
    let two = r#"{"title":"hydo-r0-4o1-c2w3","was":"hydo-r0-4o1-c0w0"}"#;
    assert_eq!(value_in(two, "r0-4o1", None), None);
    assert_eq!(tok("a b@c=d"), "a%20b%40c%3Dd");
    assert_eq!(tok("nil"), "%6Eil");
    let o = "r0-1 ack\n&r0-4o1~7 api\n&r0-4o1~7 api\n&r1-2o0~x%20y api\n@k~v var\n";
    assert_eq!(kept(o, "r0"), vec![("r0-4o1".to_string(), "7".to_string())]);
    assert_eq!(
        kept(o, "r1"),
        vec![("r1-2o0".to_string(), "x y".to_string())]
    );
    let o2 = format!("{o}&r0-5o0~9 api\n&r0-4o1~7 apidel\n");
    assert_eq!(
        live_kept(&o2, "r0"),
        vec![("r0-5o0".to_string(), "9".to_string())]
    );
    assert_eq!(kept(&o2, "r0").len(), 2);
}

/// The scripted API: notes with a title and a version. `stale`: a read answers the title of the
/// note's first version (a cache that is never refreshed). `unchecked`: an update with
/// `If-Match` is never refused.
#[derive(Default)]
struct Notes {
    notes: BTreeMap<u64, (String, u64, String)>,
    next: u64,
    stale: bool,
    unchecked: bool,
}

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
            let hs: Vec<(String, String)> = head
                .lines()
                .skip(1)
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                .collect();
            let len = hs
                .iter()
                .find(|(k, _)| k == "content-length")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(0);
            if buf.len() >= h + 4 + len {
                let first = head.lines().next().unwrap_or("").to_string();
                return (first, hs, buf[h + 4..h + 4 + len].to_vec());
            }
        }
    }
    (String::new(), Vec::new(), Vec::new())
}

fn answer(s: &mut TcpStream, status: &str, etag: Option<u64>, body: &str) {
    let e = etag.map(|v| format!("ETag: {v}\r\n")).unwrap_or_default();
    let _ = s.write_all(
        format!(
            "HTTP/1.1 {status}\r\n{e}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
}

fn title_of(body: &[u8]) -> String {
    let t = String::from_utf8_lossy(body);
    hydo_drive::net::json_field(&t, "title").unwrap_or_default()
}

fn serve(st: Arc<Mutex<Notes>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let st = st.clone();
            thread::spawn(move || {
                let (first, hs, body) = read_request(&mut s);
                let mut it = first.split_whitespace();
                let (m, path) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                let id: Option<u64> = path.strip_prefix("/notes/").and_then(|x| x.parse().ok());
                let mut g = st.lock().unwrap();
                match (m, id) {
                    ("POST", None) if path == "/notes" => {
                        g.next += 1;
                        let n = g.next;
                        let t = title_of(&body);
                        g.notes.insert(n, (t.clone(), 1, t.clone()));
                        answer(
                            &mut s,
                            "201 Created",
                            Some(1),
                            &format!("{{\"id\":{n},\"title\":\"{t}\"}}"),
                        );
                    }
                    ("GET", None) if path == "/notes" => {
                        let all: Vec<String> = g
                            .notes
                            .iter()
                            .map(|(n, (t, _, _))| format!("{{\"id\":{n},\"title\":\"{t}\"}}"))
                            .collect();
                        answer(&mut s, "200 OK", None, &format!("[{}]", all.join(",")));
                    }
                    ("GET", Some(n)) => match g.notes.get(&n) {
                        Some((t, v, first)) => {
                            let shown = if g.stale { first } else { t };
                            answer(
                                &mut s,
                                "200 OK",
                                Some(*v),
                                &format!("{{\"id\":{n},\"title\":\"{shown}\"}}"),
                            )
                        }
                        None => answer(&mut s, "404 Not Found", None, "{}"),
                    },
                    ("PUT", Some(n)) => {
                        let want: Option<u64> = hs
                            .iter()
                            .find(|(k, _)| k == "if-match")
                            .and_then(|(_, v)| v.parse().ok());
                        let unchecked = g.unchecked;
                        match g.notes.get_mut(&n) {
                            Some(x) if unchecked || want.is_none_or(|w| w == x.1) => {
                                x.0 = title_of(&body);
                                x.1 += 1;
                                let v = x.1;
                                answer(&mut s, "200 OK", Some(v), "{}")
                            }
                            Some(_) => answer(&mut s, "412 Precondition Failed", None, "{}"),
                            None => answer(&mut s, "404 Not Found", None, "{}"),
                        }
                    }
                    ("DELETE", Some(n)) => {
                        if g.notes.remove(&n).is_some() {
                            answer(&mut s, "204 No Content", None, "")
                        } else {
                            answer(&mut s, "404 Not Found", None, "{}")
                        }
                    }
                    _ => answer(&mut s, "404 Not Found", None, "{}"),
                }
            });
        }
    });
    a
}

fn records(p: &std::path::Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("HYDO-HIST "))
        .map(|l| l.split_whitespace().map(str::to_string).collect())
        .collect()
}

#[test]
fn sessions_against_a_scripted_api() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let st = Arc::new(Mutex::new(Notes::default()));
    let a = serve(st.clone());
    let conf = dir.join("plan");
    std::fs::write(
        &conf,
        format!(
            "settle 2\nresource r0 http {a}\n  header Content-Type: application/json\n  write POST /notes {{\"title\":\"{{v}}\"}}\n  sid json id\n  read /notes/{{sid}}\n  list /notes\n  update PUT /notes/{{sid}} {{\"title\":\"{{v}}\"}}\n  delete DELETE /notes/{{sid}}\n  field title\n  version header ETag\n  consistency 3 25 3 1\n"
        ),
    )
    .unwrap();
    let hist = dir.join("hist");
    let outc = dir.join("outcomes");
    std::env::set_var("HYDO_DRIVE_CONF", &conf);
    std::env::set_var("HYDO_DRIVE_STATE", dir.join("state"));
    std::env::set_var("HYDO_HIST_OUT", &hist);
    std::env::set_var("HYDO_OUTCOMES", &outc);
    std::env::set_var("HYDO_SEED", "5");
    let run = |args: &[&str]| {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut o = Vec::new();
        let mut e = Vec::new();
        let c = hydo_drive::main_with(&a, &mut o, &mut e);
        (c, String::from_utf8_lossy(&o).to_string())
    };
    std::env::set_var("HYDO_CMD_ID", "4");
    let (c, out) = run(&["api"]);
    assert_eq!(c, 0, "{out}");
    assert!(out.contains("session 4 of resource r0"), "{out}");
    let rs = records(&hist);
    // every record is of the history api.r0, by the setup or one of the three clients
    assert!(rs.iter().all(|r| r[0] == "api.r0"), "{rs:?}");
    let procs: std::collections::BTreeSet<&str> = rs.iter().map(|r| r[1].as_str()).collect();
    assert_eq!(
        procs.into_iter().collect::<Vec<_>>(),
        ["4.0", "4.1", "4.2", "4.3"]
    );
    // the three creates of the setup, with their versions
    let creates: Vec<&Vec<String>> = rs
        .iter()
        .filter(|r| r[2] == "ok" && r[4] == "create" && r[1] == "4.0")
        .collect();
    assert_eq!(creates.len(), 3);
    assert_eq!(creates[0][5], "r0-4o0");
    assert_eq!(creates[0][6], "hydo-r0-4o0-c0w0@1");
    // updates name the version their client read; an acknowledged one names the new one
    let upd: Vec<&Vec<String>> = rs.iter().filter(|r| r[4] == "update").collect();
    assert!(!upd.is_empty());
    assert!(
        upd.iter().all(|r| r.iter().any(|w| w.starts_with("if="))),
        "{upd:?}"
    );
    assert!(upd
        .iter()
        .filter(|r| r[2] == "ok")
        .all(|r| r[6].contains('@')));
    // a delete, then reads of it find no object
    assert!(
        rs.iter().any(|r| r[4] == "delete" && r[2] == "ok"),
        "{rs:?}"
    );
    // the objects are kept for the read-back
    let o = std::fs::read_to_string(&outc).unwrap();
    assert!(o.contains("&r0-4o0~1 api\n"), "{o}");
    let (c, out) = run(&["api-final"]);
    assert_eq!(c, 0, "{out}");
    let fin: Vec<Vec<String>> = records(&hist)
        .into_iter()
        .filter(|r| r[1] == "final")
        .collect();
    let lists: Vec<&Vec<String>> = fin.iter().filter(|r| r[4] == "list").collect();
    assert_eq!(lists.len(), 2, "{fin:?}");
    // the list shows each object that its read finds, with the same value
    for r in fin.iter().filter(|r| r[4] == "get" && r[2] == "ok") {
        let shown = lists[1]
            .iter()
            .any(|w| w.starts_with(&format!("{}=", r[5])));
        assert_eq!(shown, r[6] != "nil", "{r:?} {:?}", lists[1]);
    }
    // a stale cache: reads answer the first title
    st.lock().unwrap().stale = true;
    std::env::set_var("HYDO_CMD_ID", "5");
    assert_eq!(run(&["api"]).0, 0);
    let stale_reads = records(&hist)
        .into_iter()
        .filter(|r| r[1].starts_with("5.") && r[4] == "get" && r[2] == "ok")
        .filter(|r| r[6].starts_with("hydo-") && r[6].contains("-c0w0"))
        .count();
    assert!(stale_reads > 0);
    let _ = std::fs::remove_dir_all(&dir);
}
