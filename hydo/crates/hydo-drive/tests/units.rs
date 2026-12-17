//! The plan, the wire protocols and the outcome rules against scripted servers: a Redis-compatible
//! store kept in a map (SET, GET, SAVE, PING), and an HTTP API that stores JSON bodies by id.

use hydo_drive::net::{self, Resp};
use hydo_drive::plan::{Ack, Kind, Plan, Sid};
use hydo_drive::{outcomes, read_item, write_item, Found, Outcome};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

type Store = Arc<Mutex<HashMap<String, String>>>;

/// A Redis-compatible server; `save_ok` false answers SAVE with an error.
fn redis_server(store: Store, save_ok: bool) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut b = vec![0u8; 4096];
            let n = s.read(&mut b).unwrap_or(0);
            let text = String::from_utf8_lossy(&b[..n]).to_string();
            let parts: Vec<&str> = text.split("\r\n").collect();
            // *N, $len, arg, $len, arg ...
            let args: Vec<String> = parts
                .iter()
                .skip(2)
                .step_by(2)
                .map(|x| x.to_string())
                .collect();
            let reply = match args.first().map(|x| x.to_ascii_uppercase()).as_deref() {
                Some("PING") => "+PONG\r\n".to_string(),
                Some("SET") => {
                    store
                        .lock()
                        .unwrap()
                        .insert(args[1].clone(), args[2].clone());
                    "+OK\r\n".into()
                }
                Some("GET") => match store.lock().unwrap().get(&args[1]) {
                    Some(v) => format!("${}\r\n{v}\r\n", v.len()),
                    None => "$-1\r\n".into(),
                },
                Some("SAVE") if save_ok => "+OK\r\n".into(),
                Some("SAVE") => "-ERR a save is in progress\r\n".into(),
                _ => "-ERR unknown command\r\n".into(),
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    a
}

/// An HTTP API: POST /things stores the body under a new id and answers {"id":"t<n>"} (201);
/// GET /things/<id> answers the body or 404; POST /bad answers 400.
fn http_server(store: Store) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut n = 0;
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = Vec::new();
            let mut b = [0u8; 4096];
            loop {
                let k = s.read(&mut b).unwrap_or(0);
                if k == 0 {
                    break;
                }
                buf.extend_from_slice(&b[..k]);
                let t = String::from_utf8_lossy(&buf).to_string();
                if let Some(h) = t.find("\r\n\r\n") {
                    let len = t[..h]
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if buf.len() >= h + 4 + len {
                        break;
                    }
                }
            }
            let t = String::from_utf8_lossy(&buf).to_string();
            let first = t.lines().next().unwrap_or("").to_string();
            let body = t
                .split_once("\r\n\r\n")
                .map(|x| x.1)
                .unwrap_or("")
                .to_string();
            let (status, out) = if first.starts_with("POST /things ") {
                n += 1;
                store.lock().unwrap().insert(format!("t{n}"), body);
                ("201 Created", format!("{{\"id\": \"t{n}\", \"ok\": true}}"))
            } else if let Some(rest) = first.strip_prefix("GET /things/") {
                let id = rest.split(' ').next().unwrap_or("");
                match store.lock().unwrap().get(id) {
                    Some(v) => ("200 OK", v.clone()),
                    None => ("404 Not Found", "{}".into()),
                }
            } else if first.starts_with("GET / ") {
                ("200 OK", "hi".into())
            } else {
                ("400 Bad Request", "{\"error\":\"no\"}".into())
            };
            // chunked for the reads, Content-Length for the writes
            let reply = if first.starts_with("GET") {
                format!(
                    "HTTP/1.1 {status}\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{out}\r\n0\r\n\r\n",
                    out.len()
                )
            } else {
                format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{out}",
                    out.len()
                )
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    a
}

#[test]
fn the_plan_reads() {
    let p = Plan::parse(
        "settle 5\nresource r0 redis df1:6379\n  service df1\n  ack save\n  replica df2:6379\n\
         resource r1 http m:7700\n  header X-Key: k\n  setup PUT /indexes/hydo {\"primaryKey\":\"id\"}\n\
         \x20 write POST /indexes/hydo/documents [{\"id\":\"{id}\",\"v\":\"{v}\"}]\n  sid json taskUid\n  read /x/{id}\n  guess\n",
    )
    .unwrap();
    assert_eq!(p.settle_s, 5);
    assert_eq!(p.resources[0].kind, Kind::Redis);
    assert_eq!(p.resources[0].ack, Ack::Save);
    assert_eq!(p.resources[0].replicas, vec!["df2:6379".to_string()]);
    let r = &p.resources[1];
    assert_eq!(r.headers, vec![("X-Key".to_string(), "k".to_string())]);
    assert_eq!(r.setup[0].body, "{\"primaryKey\":\"id\"}");
    assert_eq!(
        r.write.as_ref().unwrap().body,
        "[{\"id\":\"{id}\",\"v\":\"{v}\"}]"
    );
    assert_eq!(r.sid, Sid::Json("taskUid".into()));
    assert!(r.guess);
    for bad in [
        "resource r0 amqp a:1\n",
        "resource r0 s3 a:1\n",
        "resource r0 http a:1\n  login POST /l {}\n  write POST /x\n  read /x\n",
        "resource r0 http a:1\n  write POST /x\n",
        "  ack save\n",
        "resource r0 redis a:1\n  ack sometimes\n",
        "",
    ] {
        assert!(Plan::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn resp_and_http_parse() {
    assert_eq!(net::resp_parse(b"+OK\r\n"), Some(Resp::Simple("OK".into())));
    assert_eq!(
        net::resp_parse(b"$3\r\nabc\r\n"),
        Some(Resp::Bulk(Some(b"abc".to_vec())))
    );
    assert_eq!(net::resp_parse(b"$-1\r\n"), Some(Resp::Bulk(None)));
    assert_eq!(
        net::resp_parse(b"*2\r\n:1\r\n-ERR x\r\n"),
        Some(Resp::Array(Some(vec![
            Resp::Int(1),
            Resp::Error("ERR x".into())
        ])))
    );
    assert!(net::http_parse(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nab", false).is_none());
    let a = net::http_parse(
        b"HTTP/1.1 202 Accepted\r\nContent-Length: 2\r\n\r\nok",
        false,
    )
    .unwrap();
    assert_eq!((a.status, a.text()), (202, "ok".to_string()));
    assert_eq!(
        net::json_field(r#"{"a":{"taskUid": 12,"x":"y"}}"#, "taskUid").as_deref(),
        Some("12")
    );
    assert_eq!(
        net::json_field(r#"{"id":"a\"b"}"#, "id").as_deref(),
        Some("a\"b")
    );
    assert_eq!(net::json_field(r#"{"ids":1}"#, "id"), None);
}

#[test]
fn outcomes_and_system_ids() {
    let (o, s) = outcomes("r0-1 ack\nr0-2 unknown\nr1-3~t%3D9 ack\nr1-3 ack\nr0-2 failed\n");
    assert_eq!(o.get("r0-2").map(String::as_str), Some("failed"));
    assert_eq!(o.get("r1-3").map(String::as_str), Some("ack"));
    assert_eq!(s.get("r1-3").map(String::as_str), Some("t=9"));
    assert!(!o.contains_key("r1-3~t%3D9"));
}

#[test]
fn redis_writes_and_reads() {
    let store: Store = Arc::new(Mutex::new(HashMap::new()));
    let a = redis_server(store.clone(), true);
    let p = Plan::parse(&format!("resource r0 redis {a}\n  ack save\n")).unwrap();
    let r = &p.resources[0];
    assert_eq!(write_item(r, "r0-1"), Outcome::Ack("r0-1".into()));
    assert_eq!(
        store.lock().unwrap().get("hd:r0-1").map(String::as_str),
        Some("hydo-r0-1")
    );
    assert_eq!(read_item(r, &r.addr, "r0-1", "r0-1"), Found::Yes);
    assert!(matches!(
        read_item(r, &r.addr, "r0-2", "r0-2"),
        Found::No(_)
    ));
    store
        .lock()
        .unwrap()
        .insert("hd:r0-3".into(), "other".into());
    assert!(matches!(
        read_item(r, &r.addr, "r0-3", "r0-3"),
        Found::No(_)
    ));
    // a SET whose SAVE fails is in memory only: its outcome is unknown
    let b = redis_server(store.clone(), false);
    let p = Plan::parse(&format!("resource r0 redis {b}\n  ack save\n")).unwrap();
    assert!(matches!(
        write_item(&p.resources[0], "r0-4"),
        Outcome::Unknown(_)
    ));
    // a server that is not there: the write never left
    let p = Plan::parse("resource r0 redis 127.0.0.1:1\n").unwrap();
    assert!(matches!(
        write_item(&p.resources[0], "r0-5"),
        Outcome::Fail(_)
    ));
    assert!(matches!(
        read_item(&p.resources[0], "127.0.0.1:1", "r0-5", "r0-5"),
        Found::NoAnswer(_)
    ));
}

#[test]
fn http_writes_and_reads() {
    let store: Store = Arc::new(Mutex::new(HashMap::new()));
    let a = http_server(store.clone());
    let p = Plan::parse(&format!(
        "resource r1 http {a}\n  write POST /things {{\"name\":\"{{v}}\"}}\n  sid json id\n  read /things/{{sid}}\n\
         resource r2 http {a}\n  write POST /bad {{}}\n  read /things/{{id}}\n"
    ))
    .unwrap();
    let r = &p.resources[0];
    let Outcome::Ack(sid) = write_item(r, "r1-7") else {
        panic!()
    };
    assert_eq!(sid, "t1");
    assert_eq!(read_item(r, &r.addr, "r1-7", &sid), Found::Yes);
    assert!(matches!(read_item(r, &r.addr, "r1-8", "t99"), Found::No(_)));
    assert!(matches!(
        write_item(&p.resources[1], "r2-1"),
        Outcome::Fail(_)
    ));
}

/// The commands with their records, in one test (they read the environment).
#[test]
fn write_then_read_back() {
    let dir = std::env::temp_dir().join(format!("hydo-drive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store: Store = Arc::new(Mutex::new(HashMap::new()));
    let a = redis_server(store.clone(), true);
    let h = http_server(Arc::new(Mutex::new(HashMap::new())));
    let conf = dir.join("plan");
    std::fs::write(
        &conf,
        format!(
            "settle 1\nresource r0 redis {a}\n  ack reply\nresource r1 http {h}\n  write POST /things {{\"v\":\"{{v}}\"}}\n  sid json id\n  read /things/{{sid}}\n"
        ),
    )
    .unwrap();
    let hist = dir.join("hist");
    let outc = dir.join("outcomes");
    std::env::set_var("HYDO_DRIVE_CONF", &conf);
    std::env::set_var("HYDO_HIST_OUT", &hist);
    std::env::set_var("HYDO_OUTCOMES", &outc);
    std::env::set_var("HYDO_ACKED", dir.join("acked"));
    let run = |args: &[&str]| {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut o = Vec::new();
        let mut e = Vec::new();
        let c = hydo_drive::main_with(&a, &mut o, &mut e);
        (c, String::from_utf8_lossy(&o).to_string())
    };
    for (seed, id) in [("0", "1"), ("1", "2"), ("2", "3")] {
        std::env::set_var("HYDO_SEED", seed);
        std::env::set_var("HYDO_CMD_ID", id);
        assert_eq!(run(&["write"]).0, 0);
    }
    let o = std::fs::read_to_string(&outc).unwrap();
    assert!(o.contains("r1-2~t1 ack\nr1-2 ack"), "{o}");
    // one acknowledged key lost
    store.lock().unwrap().remove("hd:r0-3");
    let (c, out) = run(&["readback"]);
    assert_eq!(c, 0);
    assert!(
        out.ends_with(
            "read back 3 of 3 items: 1 acknowledged items missing, 0 without an answer\n"
        ),
        "{out}"
    );
    let h = std::fs::read_to_string(&hist).unwrap();
    assert!(
        h.contains(" invoke ") && h.contains(" send r0 r0-1\n"),
        "{h}"
    );
    assert!(h.contains("send r1 r1-2;o=t1\n"), "{h}");
    assert!(h.contains("r0-1;o=r0-1;s=ok;f=1"), "{h}");
    assert!(h.contains("r0-3;o=r0-3;s=ok;f=0"), "{h}");
    assert!(h.contains("r1-2;o=t1;s=ok;f=1"), "{h}");
    assert_eq!(run(&["serves"]).0, 0);
    assert_eq!(run(&["init"]).0, 0);
    assert_eq!(run(&["ready", "redis", &a]).0, 0);
    assert_eq!(run(&["ready", "redis", "127.0.0.1:1"]).0, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 445 (tentative number): a documented loss after a fault that restarts the
/// resource's service (a store that keeps its data in memory, ntfy without its cache file): a
/// kill of that service counts, a kill of another does not, and a plan line with an unknown
/// fault is refused.
#[test]
fn documented_loss_after_a_restart_of_the_service() {
    let p = Plan::parse(
        "resource r0 http ntfy:80\n  service ntfy\n  write PUT /hydo-{id} {v}\n  sid client\n  read /hydo-{id}/json?poll=1&since=all\n  documented kill,stop,restart,cut,power-loss ntfy keeps its messages in memory\n",
    )
    .unwrap();
    let r = &p.resources[0];
    let dir = std::env::temp_dir().join(format!("hydo-drive-doc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("faults");
    std::env::set_var("HYDO_FAULTS", &f);
    std::fs::write(&f, "kill other boot=1 step=3\n").unwrap();
    assert_eq!(hydo_drive::ops::documented_fault(r), None);
    std::fs::write(&f, "pause ntfy boot=1 step=2\nkill ntfy boot=1 step=3\n").unwrap();
    assert_eq!(
        hydo_drive::ops::documented_fault(r),
        Some((
            "a kill of ntfy".to_string(),
            "ntfy keeps its messages in memory".to_string()
        ))
    );
    std::fs::write(&f, "stop ntfy boot=1 step=3\n").unwrap();
    assert_eq!(
        hydo_drive::ops::documented_fault(r).map(|x| x.0),
        Some("a stop of ntfy".to_string())
    );
    std::env::remove_var("HYDO_FAULTS");
    let _ = std::fs::remove_dir_all(&dir);
    let e = Plan::parse(
        "resource r0 http ntfy:80\n  write PUT /a {v}\n  read /a\n  documented pause x\n",
    )
    .unwrap_err();
    assert!(
        e.contains("documented cut|power-loss|kill|stop|restart"),
        "{e}"
    );
}
