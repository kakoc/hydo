//! The drivers of Milestone 427 against known values and scripted servers: SHA-256, HMAC, the
//! CRCs and base64; Kafka's record batch; an HTTP API behind a sign-in that takes multipart
//! uploads and is read back through a search and a download; a NATS server with JetStream's
//! answers; an S3 store that checks the body's SHA-256.

use hydo_drive::plan::{Kind, Plan, Token};
use hydo_drive::{bits, kafka, nats, read_item, s3, write_item, Found, Outcome};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

/// The folder of the drive's kept sessions in this test program. The drive reads
/// `$HYDO_DRIVE_STATE` on every sign-in, and the tests run in parallel in one process: a test
/// that set the variable to its own folder moved the sessions of the others, which then missed
/// their session file about once in 40 runs (Milestone 532). So every test that signs in calls
/// this first: the variable is set once, to one folder of this process, and each test signs in
/// to a resource of its own (`r2`, `r3`, ...), so their session files differ.
fn state() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("hydo-drive-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("HYDO_DRIVE_STATE", &d);
        d
    })
}

#[test]
fn the_algorithms() {
    assert_eq!(
        bits::hex(&bits::sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        bits::hex(&bits::sha256(&[b'a'; 200])),
        "c2a908d98f5df987ade41b5fce213067efbcc21ef2240212a41e54b5e7c28ae5"
    );
    // RFC 4231, test case 2
    assert_eq!(
        bits::hex(&bits::hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    assert_eq!(bits::crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(bits::crc32c(b"123456789"), 0xe306_9283);
    assert_eq!(bits::b64_encode(b"hydo-r1"), "aHlkby1yMQ==");
    assert_eq!(bits::b64_decode("aHlkby1yMQ==").unwrap(), b"hydo-r1");
    assert_eq!(bits::utc(1_700_000_000), (2023, 11, 14, 22, 13, 20));
    let png = bits::file_bytes("r1-7", "a.png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(png, bits::file_bytes("r1-7", "b.png"));
    assert_ne!(png, bits::file_bytes("r1-8", "a.png"));
    assert!(bits::file_bytes("r1-7", "a.txt").starts_with(b"hydo-r1-7 "));
}

#[test]
fn a_kafka_record_batch() {
    let b = kafka::record_batch(b"r5-3", b"hydo-r5-3", 1_700_000_000_000);
    assert_eq!(b[16], 2, "magic");
    let crc = u32::from_be_bytes(b[17..21].try_into().unwrap());
    assert_eq!(crc, bits::crc32c(&b[21..]));
    let mut two = b.clone();
    let mut second = kafka::record_batch(b"r5-4", b"hydo-r5-4", 1);
    second[..8].copy_from_slice(&7i64.to_be_bytes());
    two.extend_from_slice(&second);
    let recs = kafka::batches(&two).unwrap();
    assert_eq!(
        recs,
        vec![
            (0, b"r5-3".to_vec(), b"hydo-r5-3".to_vec()),
            (7, b"r5-4".to_vec(), b"hydo-r5-4".to_vec())
        ]
    );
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
                return (first, hs, buf[h + 4..h + 4 + len].to_vec());
            }
        }
    }
    (String::new(), Vec::new(), Vec::new())
}

fn answer(s: &mut TcpStream, status: &str, body: &[u8], extra: &str) {
    let _ = s.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}\r\n",
            body.len()
        )
        .as_bytes(),
    );
    let _ = s.write_all(body);
}

/// An app behind a sign-in: POST /login gives a token; POST /files takes a multipart upload
/// with a `title` and a `file`; GET /search?title=X finds it; GET /files/<id>/raw gives its
/// bytes. `lose` makes the download answer other bytes.
fn app(lose: Arc<Mutex<bool>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut files: HashMap<String, (String, Vec<u8>)> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let has = |name: &str, val: &str| hs.iter().any(|(k, v)| k == name && v == val);
            // a bearer token, or Rocket.Chat's two headers (Milestone 434)
            let authed = has("authorization", "Bearer tok-1")
                || (has("x-user-id", "u-1") && has("x-auth-token", "tok-1"));
            if first.starts_with("POST /login ") {
                answer(
                    &mut s,
                    "200 OK",
                    br#"{"data":{"access_token":"tok-1","userId":"u-1","authToken":"tok-1"}}"#,
                    "",
                );
            } else if !authed {
                answer(&mut s, "401 Unauthorized", b"{}", "");
            } else if first.starts_with("POST /files ") {
                let ct = hs
                    .iter()
                    .find(|(k, _)| k == "content-type")
                    .map(|x| x.1.clone())
                    .unwrap_or_default();
                let bnd = format!("--{}", ct.split("boundary=").nth(1).unwrap_or(""));
                let mut title = String::new();
                let mut data = Vec::new();
                let text = body.clone();
                let mut at = 0;
                while let Some(k) = find(&text[at..], bnd.as_bytes()) {
                    let start = at + k + bnd.len();
                    let Some(h) = find(&text[start..], b"\r\n\r\n") else {
                        break;
                    };
                    let head = String::from_utf8_lossy(&text[start..start + h]).to_string();
                    let cstart = start + h + 4;
                    let Some(e) = find(&text[cstart..], bnd.as_bytes()) else {
                        break;
                    };
                    let content = text[cstart..cstart + e - 2].to_vec();
                    if head.contains("name=\"title\"") {
                        title = String::from_utf8_lossy(&content).to_string();
                    } else if head.contains("filename=") {
                        data = content;
                    }
                    at = cstart + e;
                }
                let id = format!("f{}", files.len() + 1);
                files.insert(id.clone(), (title, data));
                answer(
                    &mut s,
                    "201 Created",
                    format!("{{\"data\":{{\"id\":\"{id}\"}}}}").as_bytes(),
                    "",
                );
            } else if let Some(q) = first.strip_prefix("GET /search?title=") {
                let t = q.split(' ').next().unwrap_or("");
                let hit: Vec<String> = files
                    .iter()
                    .filter(|(_, f)| f.0 == t)
                    .map(|(id, _)| format!("{{\"id\":\"{id}\",\"title\":\"{t}\"}}"))
                    .collect();
                answer(
                    &mut s,
                    "200 OK",
                    format!(
                        "{{\"count\":{},\"results\":[{}]}}",
                        hit.len(),
                        hit.join(",")
                    )
                    .as_bytes(),
                    "",
                );
            } else if let Some(q) = first.strip_prefix("GET /files/") {
                let id = q.split('/').next().unwrap_or("");
                match files.get(id) {
                    Some((_, d)) if *lose.lock().unwrap() => {
                        answer(&mut s, "200 OK", &vec![0u8; d.len()], "")
                    }
                    Some((_, d)) => answer(&mut s, "200 OK", d, ""),
                    None => answer(&mut s, "404 Not Found", b"{}", ""),
                }
            } else {
                answer(&mut s, "400 Bad Request", b"{}", "");
            }
        }
    });
    a
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

#[test]
fn an_upload_behind_a_sign_in() {
    let dir = state();
    let lose = Arc::new(Mutex::new(false));
    let a = app(lose.clone());
    let p = Plan::parse(&format!(
        "resource r2 http {a}\n  login POST /login {{\"email\":\"a@b.c\",\"password\":\"pw\"}}\n  token json data.access_token\n\
         \x20 write POST /files multipart title={{v}} file=@{{id}}.png\n  sid json data.id\n\
         \x20 read /search?title={{v}}\n  ref results.0.id\n  read /files/{{ref}}/raw\n  expect file\n"
    ))
    .unwrap();
    let r = &p.resources[0];
    assert_eq!(r.tokens, vec![Token::Json("data.access_token".into())]);
    assert_eq!(r.reads.len(), 2);
    assert_eq!(write_item(r, "r2-1"), Outcome::Ack("f1".into()));
    // the session is kept for the next process
    assert!(std::fs::read_to_string(dir.join("r2.session"))
        .unwrap()
        .contains("Bearer tok-1"));
    assert_eq!(write_item(r, "r2-2"), Outcome::Ack("f2".into()));
    assert_eq!(read_item(r, &r.addr, "r2-1", "f1"), Found::Yes);
    assert!(matches!(
        read_item(r, &r.addr, "r2-9", "f9"),
        Found::No(w) if w.contains("without results.0.id") || w.contains("without id")
    ));
    *lose.lock().unwrap() = true;
    assert!(
        matches!(read_item(r, &r.addr, "r2-2", "f2"), Found::No(w) if w.contains("other bytes"))
    );
    // a stale session signs in again
    std::fs::write(dir.join("r2.session"), "Authorization\tBearer old\n").unwrap();
    assert_eq!(write_item(r, "r2-3"), Outcome::Ack("f3".into()));
}

type Messages = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A NATS server with JetStream's answers: a publish to `hydo.>` is stored and answered with its
/// sequence; `MSG.GET` gives the last message of a subject; `CREATE` answers that the stream
/// exists; another subject has no responders (503).
fn nats_server() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    let store: Messages = Arc::new(Mutex::new(Vec::new()));
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut w) = s else { continue };
            let store = store.clone();
            let mut r = BufReader::new(w.try_clone().unwrap());
            let _ = w.write_all(b"INFO {\"server_id\":\"x\",\"headers\":true}\r\n");
            let mut line = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let f: Vec<String> = line.split_whitespace().map(String::from).collect();
                match f.first().map(String::as_str) {
                    Some("PING") => {
                        let _ = w.write_all(b"PONG\r\n");
                    }
                    Some("PUB") => {
                        let n: usize = f[3].parse().unwrap();
                        let mut b = vec![0u8; n + 2];
                        r.read_exact(&mut b).unwrap();
                        b.truncate(n);
                        let subj = &f[1];
                        let reply = &f[2];
                        let out: Option<String> = if let Some(item) = subj.strip_prefix("hydo.") {
                            let mut st = store.lock().unwrap();
                            st.push((item.to_string(), b));
                            Some(format!("{{\"stream\":\"hydo\",\"seq\":{}}}", st.len()))
                        } else if subj == "$JS.API.STREAM.MSG.GET.hydo" {
                            let q = String::from_utf8_lossy(&b).to_string();
                            let want = q
                                .split("hydo.")
                                .nth(1)
                                .unwrap_or("")
                                .split('"')
                                .next()
                                .unwrap_or("")
                                .to_string();
                            let st = store.lock().unwrap();
                            Some(match st.iter().rev().find(|x| x.0 == want) {
                                Some((_, d)) => format!(
                                    "{{\"message\":{{\"subject\":\"hydo.{want}\",\"seq\":1,\"data\":\"{}\"}}}}",
                                    bits::b64_encode(d)
                                ),
                                None => "{\"error\":{\"code\":404,\"err_code\":10037,\"description\":\"no message found\"}}".into(),
                            })
                        } else if subj.starts_with("$JS.API.STREAM.CREATE.") {
                            Some("{\"error\":{\"code\":400,\"err_code\":10058,\"description\":\"stream name already in use\"}}".into())
                        } else {
                            None
                        };
                        let msg = match out {
                            Some(o) => format!("MSG {reply} 1 {}\r\n{o}\r\n", o.len()),
                            None => "HMSG x 1 16 16\r\nNATS/1.0 503\r\n\r\n\r\n".to_string(),
                        };
                        let _ = w.write_all(msg.as_bytes());
                    }
                    _ => {}
                }
            }
        }
    });
    a
}

#[test]
fn nats_jetstream() {
    let a = nats_server();
    assert!(nats::ping(&a));
    let p = Plan::parse(&format!("resource r3 nats {a}\n  stream hydo 1\n")).unwrap();
    let r = &p.resources[0];
    assert_eq!(r.kind, Kind::Nats);
    assert_eq!(write_item(r, "r3-1"), Outcome::Ack("r3-1".into()));
    assert_eq!(read_item(r, &a, "r3-1", "r3-1"), Found::Yes);
    assert!(matches!(read_item(r, &a, "r3-2", "r3-2"), Found::No(_)));
    let q = Plan::parse(&format!("resource r3 nats {a}\n  stream other\n")).unwrap();
    assert!(
        matches!(write_item(&q.resources[0], "r3-5"), Outcome::Fail(e) if e.contains("no stream"))
    );
}

/// An S3 store that keeps a PUT's body only when its `x-amz-content-sha256` matches it.
#[test]
fn s3_put_with_its_checksum() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut objs: HashMap<String, Vec<u8>> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            let signed = hs.iter().any(|(k, v)| {
                k == "authorization" && v.starts_with("AWS4-HMAC-SHA256 Credential=ak/")
            });
            let sum = hs
                .iter()
                .find(|(k, _)| k == "x-amz-content-sha256")
                .map(|x| x.1.clone())
                .unwrap_or_default();
            if !signed {
                answer(&mut s, "403 Forbidden", b"", "");
            } else if first.starts_with("PUT ") && sum != bits::hex(&bits::sha256(&body)) {
                answer(&mut s, "400 Bad Request", b"XAmzContentSHA256Mismatch", "");
            } else if first.starts_with("PUT ") {
                objs.insert(path, body);
                answer(&mut s, "200 OK", b"", "");
            } else {
                match objs.get(&path) {
                    Some(d) => answer(&mut s, "200 OK", d, ""),
                    None => answer(&mut s, "404 Not Found", b"", ""),
                }
            }
        }
    });
    let p = Plan::parse(&format!(
        "resource r4 s3 {a}\n  bucket hydo\n  keys ak sk\n"
    ))
    .unwrap();
    let r = &p.resources[0];
    assert_eq!(write_item(r, "r4-1"), Outcome::Ack("r4-1".into()));
    assert_eq!(read_item(r, &a, "r4-1", "r4-1"), Found::Yes);
    assert!(matches!(read_item(r, &a, "r4-2", "r4-2"), Found::No(_)));
    let h = s3::sign(
        "h:9000",
        "GET",
        "/b/k?x=1&a",
        b"",
        &("ak".into(), "sk".into()),
        "us-east-1",
        0,
    );
    assert_eq!(h[0].1, "19700101T000000Z");
    assert!(h[2]
        .1
        .contains("Credential=ak/19700101/us-east-1/s3/aws4_request"));
}

/// Milestone 434: a sign-in whose answer gives two tokens for two headers, as Rocket.Chat's
/// `POST /api/v1/login` gives `X-User-Id` and `X-Auth-Token`.
#[test]
fn a_sign_in_into_named_headers() {
    state();
    let a = app(Arc::new(Mutex::new(false)));
    let p = Plan::parse(&format!(
        "resource r3 http {a}\n  login POST /login {{\"user\":\"u\",\"password\":\"pw\"}}\n\
         \x20 token json data.userId as X-User-Id\n  token json data.authToken as X-Auth-Token\n\
         \x20 write POST /files multipart title={{v}} file=@{{id}}.png\n  sid json data.id\n\
         \x20 read /files/{{sid}}/raw\n  expect file\n"
    ))
    .unwrap();
    let r = &p.resources[0];
    assert_eq!(
        r.tokens,
        vec![
            Token::JsonAs("data.userId".into(), "X-User-Id".into()),
            Token::JsonAs("data.authToken".into(), "X-Auth-Token".into()),
        ]
    );
    assert_eq!(write_item(r, "r3-1"), Outcome::Ack("f1".into()));
    // the kept session (both headers) serves the next process
    assert_eq!(write_item(r, "r3-2"), Outcome::Ack("f2".into()));
    assert_eq!(read_item(r, &r.addr, "r3-1", "f1"), Found::Yes);
    // a second token line of another kind is refused
    let e = Plan::parse(&format!(
        "resource r3 http {a}\n  login POST /login {{}}\n  token json data.userId as X-User-Id\n\
         \x20 token json data.access_token\n  write POST /x {{}}\n  read /x\n"
    ))
    .unwrap_err();
    assert!(e.contains("several `token` lines"), "{e}");
}

/// Milestone 437 (tentative number): a sign-in with a form body, as Vaultwarden's
/// `POST /identity/connect/token` takes it, while the writes stay JSON.
#[test]
fn a_sign_in_with_a_form() {
    state();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut items: HashMap<String, Vec<u8>> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let h = |k: &str| {
                hs.iter()
                    .filter(|(x, _)| x == k)
                    .map(|x| x.1.clone())
                    .collect::<Vec<_>>()
            };
            if first.starts_with("POST /token ") {
                if h("content-type") == ["application/x-www-form-urlencoded"]
                    && body == b"grant_type=password&username=u%40x"
                {
                    answer(&mut s, "200 OK", b"{\"access_token\":\"t1\"}", "");
                } else {
                    answer(&mut s, "400 Bad Request", b"form?", "");
                }
            } else if h("authorization") != ["Bearer t1"] {
                answer(&mut s, "401 Unauthorized", b"", "");
            } else if first.starts_with("POST /items ") {
                if h("content-type") != ["application/json"] {
                    answer(&mut s, "415 Unsupported Media Type", b"", "");
                    continue;
                }
                let id = format!("i{}", items.len() + 1);
                items.insert(id.clone(), body);
                answer(
                    &mut s,
                    "200 OK",
                    format!("{{\"id\":\"{id}\"}}").as_bytes(),
                    "",
                );
            } else {
                let id = first
                    .split(' ')
                    .nth(1)
                    .unwrap_or("")
                    .trim_start_matches("/items/");
                match items.get(id) {
                    Some(b) => answer(&mut s, "200 OK", b, ""),
                    None => answer(&mut s, "404 Not Found", b"", ""),
                }
            }
        }
    });
    let p = Plan::parse(&format!(
        "resource r5 http {a}\n  header Content-Type: application/json\n\
         \x20 login POST /token form grant_type=password&username=u%40x\n  token json access_token\n\
         \x20 write POST /items {{\"v\":\"{{v}}\"}}\n  sid json id\n  read /items/{{sid}}\n"
    ))
    .unwrap();
    let r = &p.resources[0];
    assert!(r.login.as_ref().unwrap().form);
    assert_eq!(
        r.login.as_ref().unwrap().body,
        "grant_type=password&username=u%40x"
    );
    assert_eq!(write_item(r, "r5-1"), Outcome::Ack("i1".into()));
    assert_eq!(read_item(r, &r.addr, "r5-1", "i1"), Found::Yes);
}

/// Milestone 445 (tentative number): a sign-in form that answers with a redirect and its
/// session cookie, as Listmonk's `POST /admin/login` does (302 to the next page); a redirect
/// without the cookie (wrong credentials) is a failed sign-in, and a redirect is not taken for a
/// token of another kind.
#[test]
fn a_sign_in_that_redirects_with_its_cookie() {
    state();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut items: HashMap<String, Vec<u8>> = HashMap::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (first, hs, body) = read_request(&mut s);
            let cookie = hs
                .iter()
                .any(|(k, v)| k == "cookie" && v.contains("session=s1"));
            if first.starts_with("POST /admin/login ") {
                if body == b"username=u&password=pw" {
                    answer(
                        &mut s,
                        "302 Found",
                        b"",
                        "Location: /admin\r\nSet-Cookie: session=s1; Path=/; HttpOnly\r\n",
                    );
                } else {
                    answer(&mut s, "302 Found", b"", "Location: /admin/login\r\n");
                }
            } else if !cookie {
                answer(
                    &mut s,
                    "403 Forbidden",
                    b"{\"message\":\"invalid session\"}",
                    "",
                );
            } else if first.starts_with("POST /api/subscribers ") {
                let id = format!("{}", items.len() + 1);
                items.insert(id.clone(), body);
                answer(
                    &mut s,
                    "200 OK",
                    format!("{{\"data\":{{\"id\":{id}}}}}").as_bytes(),
                    "",
                );
            } else {
                let id = first
                    .split(' ')
                    .nth(1)
                    .unwrap_or("")
                    .trim_start_matches("/api/subscribers/");
                match items.get(id) {
                    Some(b) => answer(&mut s, "200 OK", b, ""),
                    None => answer(&mut s, "404 Not Found", b"", ""),
                }
            }
        }
    });
    let plan = |pw: &str| {
        Plan::parse(&format!(
            "resource r6 http {a}\n  login POST /admin/login form username=u&password={pw}\n  token cookie session\n\
             \x20 write POST /api/subscribers {{\"name\":\"{{v}}\"}}\n  sid json data.id\n  read /api/subscribers/{{sid}}\n"
        ))
        .unwrap()
    };
    let p = plan("pw");
    let r = &p.resources[0];
    assert_eq!(
        hydo_drive::login(r).unwrap(),
        vec![("Cookie".to_string(), "session=s1".to_string())]
    );
    let bad = plan("nope");
    let e = hydo_drive::login(&bad.resources[0]).unwrap_err();
    assert!(e.contains("without the cookie session"), "{e}");
    let other = Plan::parse(&format!(
        "resource r7 http {a}\n  login POST /admin/login form username=u&password=pw\n  token header X-Token\n\
         \x20 write POST /x {{}}\n  read /x\n"
    ))
    .unwrap();
    let e = hydo_drive::login(&other.resources[0]).unwrap_err();
    assert!(e.contains("answered 302"), "{e}");
}
