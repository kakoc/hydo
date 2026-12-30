//! Milestone 575 (tentative number): the request steps of a recorded session (src/steps.rs): a
//! `firstuser` form that answers with a redirect, a token after a scheme word in a header of its
//! own, a header whose value is a kept name, the session's CSRF token from a page's JSON, a
//! cookie or a form's input, and a multipart sign-in. Each app below is a small stand-in for the
//! kind of app that needs the step; the environment variables are the process's, so one test
//! runs the cases in order.

use hydo_drive::plan::{CsrfFrom, Plan, Token};
use hydo_drive::{read_item, steps, write_item, Found, Outcome};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

struct Req {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Req {
    fn h(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
    fn cookie(&self, k: &str) -> Option<String> {
        self.h("cookie")?.split(';').find_map(|c| {
            let (n, v) = c.trim().split_once('=')?;
            (n == k).then(|| v.to_string())
        })
    }
}

fn read_request(s: &mut TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut b = [0u8; 8192];
    loop {
        let k = s.read(&mut b).unwrap_or(0);
        if k == 0 {
            return None;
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
                let mut f = first.split(' ');
                return Some(Req {
                    method: f.next().unwrap_or("").to_string(),
                    path: f.next().unwrap_or("").to_string(),
                    headers: lines
                        .filter_map(|l| l.split_once(": "))
                        .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                        .collect(),
                    body: String::from_utf8_lossy(&buf[h + 4..h + 4 + len]).to_string(),
                });
            }
        }
    }
}

/// An answer: status line, extra header lines (each ending in `\r\n`), body.
type Ans = (String, String, String);

fn ans(status: &str, extra: &str, body: &str) -> Ans {
    (status.to_string(), extra.to_string(), body.to_string())
}

/// A server that answers each request with `f`, and logs `METHOD path`.
fn serve<F>(log: Arc<Mutex<Vec<String>>>, mut f: F) -> String
where
    F: FnMut(&Req) -> Ans + Send + 'static,
{
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let Some(q) = read_request(&mut s) else {
                continue;
            };
            log.lock().unwrap().push(format!("{} {}", q.method, q.path));
            let (st, extra, body) = f(&q);
            let _ = s.write_all(
                format!(
                    "HTTP/1.1 {st}\r\nContent-Length: {}\r\n{extra}\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });
    a
}

fn field(body: &str, k: &str) -> String {
    hydo_drive::net::json_field(body, k).unwrap_or_default()
}

fn form(body: &str, k: &str) -> String {
    let v = body
        .split('&')
        .find_map(|p| {
            p.split_once('=')
                .filter(|x| x.0 == k)
                .map(|x| x.1.to_string())
        })
        .unwrap_or_default();
    v.replace("%3D", "=")
        .replace("%2B", "+")
        .replace("%2F", "/")
}

/// The value of a multipart part.
fn part(body: &str, k: &str) -> Option<String> {
    let pat = format!("name=\"{k}\"\r\n\r\n");
    let at = body.find(&pat)?;
    let rest = &body[at + pat.len()..];
    rest.split("\r\n").next().map(str::to_string)
}

/// Runs `hydo-drive init` with this plan in a new state folder.
fn init(dir: &Path, name: &str, plan: &str) -> (i32, String) {
    let st = dir.join(name);
    let _ = std::fs::remove_dir_all(&st);
    std::fs::create_dir_all(&st).unwrap();
    std::env::set_var("HYDO_DRIVE_STATE", st.join("state"));
    std::fs::write(st.join("plan.conf"), plan).unwrap();
    std::env::set_var("HYDO_DRIVE_CONF", st.join("plan.conf"));
    std::env::set_var("HYDO_HIST_OUT", st.join("hist"));
    std::env::set_var("HYDO_OUTCOMES", st.join("outcomes"));
    std::env::set_var("HYDO_ACKED", st.join("acked"));
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let c = hydo_drive::main_with(&["init".to_string()], &mut o, &mut e);
    (
        c,
        format!(
            "{}{}",
            String::from_utf8_lossy(&o),
            String::from_utf8_lossy(&e)
        ),
    )
}

/// A note app's first start (a new document, then its password by a form that answers 302 to
/// the sign-in page), and an API whose sign-in answers a token that later requests send as it
/// is in `Authorization`.
fn notes(log: Arc<Mutex<Vec<String>>>) -> String {
    let mut pw: Option<String> = None;
    let mut doc = false;
    let mut notes: HashMap<String, String> = HashMap::new();
    serve(log, move |q| {
        match (q.method.as_str(), q.path.split('?').next().unwrap_or("")) {
            ("POST", "/api/setup/new-document") if !doc => {
                doc = true;
                ans("204 No Content", "", "")
            }
            ("POST", "/api/setup/new-document") => ans("400 Bad Request", "", "{}"),
            ("POST", "/set-password") if doc && pw.is_none() => {
                pw = Some(form(&q.body, "password1"));
                ans(
                    "302 Found",
                    "Location: login\r\n",
                    "Found. Redirecting to login",
                )
            }
            ("POST", "/set-password") => ans("302 Found", "Location: login\r\n", ""),
            ("POST", "/etapi/auth/login") if pw.as_deref() == Some(&field(&q.body, "password")) => {
                ans("201 Created", "", "{\"authToken\":\"tok+1/=\"}")
            }
            ("POST", "/etapi/auth/login") => ans("401 Unauthorized", "", "{}"),
            _ if q.h("authorization") != Some("tok+1/=") => ans("401 Unauthorized", "", "{}"),
            ("POST", "/etapi/create-note") => {
                let id = format!("n{}", notes.len() + 1);
                notes.insert(id.clone(), field(&q.body, "title"));
                ans(
                    "201 Created",
                    "",
                    &format!("{{\"note\":{{\"noteId\":\"{id}\"}}}}"),
                )
            }
            ("GET", p) => match notes.get(p.trim_start_matches("/etapi/notes/")) {
                Some(t) => ans("200 OK", "", &format!("{{\"title\":\"{t}\"}}")),
                None => ans("404 Not Found", "", "{}"),
            },
            _ => ans("404 Not Found", "", "{}"),
        }
    })
}

/// A music server: its first user by a request that works once, a sign-in whose token goes as
/// `x-nd-authorization: Bearer <token>` (an `Authorization` header is refused), an app key that
/// a setup request gives and the write sends in `X-App-Key`.
fn music(log: Arc<Mutex<Vec<String>>>) -> String {
    let mut admin = false;
    let mut lists: HashMap<String, String> = HashMap::new();
    serve(log, move |q| {
        let bearer = q.h("x-nd-authorization") == Some("Bearer jwt-7");
        match (q.method.as_str(), q.path.as_str()) {
            ("POST", "/auth/createAdmin") if !admin => {
                admin = true;
                ans("200 OK", "", "{\"token\":\"jwt-6\"}")
            }
            ("POST", "/auth/createAdmin") => ans("403 Forbidden", "", "{}"),
            ("POST", "/auth/login") if admin => ans("200 OK", "", "{\"token\":\"jwt-7\"}"),
            _ if q.h("authorization").is_some() || !bearer => ans("401 Unauthorized", "", "{}"),
            // the setup request that gives the key must not send a key that has no value
            ("POST", "/api/app") if q.h("x-app-key").is_none() => {
                ans("200 OK", "", "{\"key\":\"k-55\"}")
            }
            ("POST", "/api/app") => ans("400 Bad Request", "", "{}"),
            ("POST", "/api/playlist") if q.h("x-app-key") == Some("k-55") => {
                let id = format!("p{}", lists.len() + 1);
                lists.insert(id.clone(), field(&q.body, "name"));
                ans("200 OK", "", &format!("{{\"id\":\"{id}\"}}"))
            }
            ("POST", "/api/playlist") => ans("403 Forbidden", "", "{}"),
            ("GET", p) => match lists.get(p.trim_start_matches("/api/playlist?id=")) {
                Some(n) => ans("200 OK", "", &format!("{{\"name\":\"{n}\"}}")),
                None => ans("404 Not Found", "", "{}"),
            },
            _ => ans("404 Not Found", "", "{}"),
        }
    })
}

/// A web app with CSRF tokens: its sign-in form sends the token of the page's `<input>` and its
/// cookie (`pre`), and each write sends the session's token from `/bootstrap` in a header, or
/// the cookie's in a form field (`cookie`). Its sign-in is a multipart form.
fn forms(log: Arc<Mutex<Vec<String>>>) -> String {
    let mut n = 0u32;
    let mut sessions: HashMap<String, String> = HashMap::new();
    let mut items: HashMap<String, String> = HashMap::new();
    serve(log, move |q| {
        n += 1;
        match (q.method.as_str(), q.path.split('?').next().unwrap_or("")) {
            ("GET", "/login") => ans(
                "200 OK",
                &format!("Set-Cookie: pre=p{n}; Path=/\r\nContent-Type: text/html\r\n"),
                &format!(
                    "<html><form><input type=\"hidden\" name=\"_token\" value=\"p{n}\"><meta name=\"other\" content=\"x\"></form></html>"
                ),
            ),
            ("POST", "/login") => {
                let ct = q.h("content-type").unwrap_or("");
                let tok = part(&q.body, "_token").unwrap_or_default();
                if !ct.starts_with("multipart/form-data; boundary=")
                    || q.cookie("pre").as_deref() != Some(tok.as_str())
                    || part(&q.body, "password").as_deref() != Some("pw1")
                {
                    return ans("403 Forbidden", "", "bad sign-in");
                }
                let sid = format!("s{n}");
                sessions.insert(sid.clone(), format!("c{n}%3D"));
                ans(
                    "302 Found",
                    &format!("Location: /\r\nSet-Cookie: sid={sid}; HttpOnly\r\n"),
                    "",
                )
            }
            _ => {
                let Some(csrf) = q.cookie("sid").and_then(|s| sessions.get(&s).cloned()) else {
                    return ans("401 Unauthorized", "", "{}");
                };
                let plain = csrf.replace("%3D", "=");
                match (q.method.as_str(), q.path.as_str()) {
                    ("GET", "/") => ans(
                        "200 OK",
                        &format!("Set-Cookie: XSRF-TOKEN={csrf}; Path=/\r\n"),
                        "<html></html>",
                    ),
                    ("GET", "/bootstrap") => {
                        ans("200 OK", "", &format!("{{\"csrfToken\":\"{plain}\"}}"))
                    }
                    ("POST", "/api/items") if q.h("x-csrf-token") == Some(plain.as_str()) => {
                        let id = format!("i{}", items.len() + 1);
                        items.insert(id.clone(), field(&q.body, "title"));
                        ans("200 OK", "", &format!("{{\"id\":\"{id}\"}}"))
                    }
                    ("POST", "/form/items")
                        if form(&q.body, "_csrf") == plain
                            && q.cookie("XSRF-TOKEN").as_deref() == Some(csrf.as_str()) =>
                    {
                        let id = format!("i{}", items.len() + 1);
                        items.insert(id.clone(), form(&q.body, "title"));
                        ans("200 OK", "", &format!("{{\"id\":\"{id}\"}}"))
                    }
                    ("POST", _) => ans("403 Forbidden", "", "csrf"),
                    ("GET", p) => match items.get(p.trim_start_matches("/api/items/")) {
                        Some(t) => ans("200 OK", "", &format!("{{\"title\":\"{t}\"}}")),
                        None => ans("404 Not Found", "", "{}"),
                    },
                    _ => ans("404 Not Found", "", "{}"),
                }
            }
        }
    })
}

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("hydo-drive-steps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_steps_of_a_recorded_session() {
    let dir = dir();

    // 1. a first start whose password form answers 302, then a token sent as it is
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = notes(log.clone());
    let plan = format!(
        "resource r0 http {a}\n\
         \x20 header Content-Type: application/json\n\
         \x20 firstuser POST /api/setup/new-document?skipDemoDb {{\"locale\":\"en\"}}\n\
         \x20 firstuser POST /set-password form password1=notes-pass-1&password2=notes-pass-1\n\
         \x20 login POST /etapi/auth/login {{\"password\":\"notes-pass-1\"}}\n\
         \x20 token json authToken as Authorization\n\
         \x20 write POST /etapi/create-note {{\"parentNoteId\":\"root\",\"title\":\"{{v}}\"}}\n\
         \x20 sid json note.noteId\n\
         \x20 read /etapi/notes/{{sid}}\n"
    );
    let (c, out) = init(&dir, "notes", &plan);
    assert_eq!(c, 0, "{out}");
    assert!(out.contains("r0 signs in with login line 1 of 1"), "{out}");
    assert!(out.contains("r0 takes a write and shows it"), "{out}");
    assert_eq!(
        log.lock().unwrap()[..3],
        [
            "POST /api/setup/new-document?skipDemoDb",
            "POST /set-password",
            "POST /etapi/auth/login"
        ]
    );
    let p = Plan::parse(&plan).unwrap();
    let r = &p.resources[0];
    let o = write_item(r, "r0-3");
    let Outcome::Ack(sid) = o else {
        panic!("{o:?}")
    };
    assert!(matches!(read_item(r, &r.addr, "r0-3", &sid), Found::Yes));

    // 2. a token after `Bearer` in a header of its own, and a header with a kept name
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = music(log.clone());
    let plan = format!(
        "resource r1 http {a}\n\
         \x20 header Content-Type: application/json\n\
         \x20 header X-App-Key: {{appkey}}\n\
         \x20 firstuser POST /auth/createAdmin {{\"username\":\"admin\",\"password\":\"pw\"}}\n\
         \x20 login POST /auth/login {{\"username\":\"admin\",\"password\":\"pw\"}}\n\
         \x20 token json token as x-nd-authorization Bearer\n\
         \x20 setup POST /api/app {{\"name\":\"hydo\"}}\n\
         \x20 keep appkey key\n\
         \x20 write POST /api/playlist {{\"name\":\"{{v}}\",\"public\":true}}\n\
         \x20 sid json id\n\
         \x20 read /api/playlist?id={{sid}}\n"
    );
    let p = Plan::parse(&plan).unwrap();
    assert_eq!(
        p.resources[0].tokens,
        vec![Token::JsonAsScheme(
            "token".into(),
            "x-nd-authorization".into(),
            "Bearer".into()
        )]
    );
    let (c, out) = init(&dir, "music", &plan);
    assert_eq!(c, 0, "{out}");
    assert!(out.contains("r1 takes a write and shows it"), "{out}");
    let session = std::fs::read_to_string(dir.join("music/state/r1.session")).unwrap();
    assert_eq!(session, "x-nd-authorization\tBearer jwt-7\n");
    let r = &p.resources[0];
    let o = write_item(r, "r1-4");
    let Outcome::Ack(sid) = o else {
        panic!("{o:?}")
    };
    assert!(matches!(read_item(r, &r.addr, "r1-4", &sid), Found::Yes));
    // the plan's header without a value for its name is not sent; with one, it is filled in
    let h = vec![
        ("X-App-Key".to_string(), "{appkey}".to_string()),
        ("X-Other".to_string(), "{nothing}".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    assert_eq!(
        steps::filled(&h),
        vec![
            ("X-App-Key".to_string(), "k-55".to_string()),
            ("Accept".to_string(), "application/json".to_string())
        ]
    );
    assert!(steps::has_name("a {appkey} b"));
    assert!(!steps::has_name("{\"a\":1}"));

    // 3. CSRF tokens: an <input> before the multipart sign-in, the session's token from a JSON
    // page in a header, and from a cookie in a form field
    let log = Arc::new(Mutex::new(Vec::new()));
    let a = forms(log.clone());
    let plan = format!(
        "resource r2 http {a}\n\
         \x20 header Content-Type: application/json\n\
         \x20 header X-CSRF-Token: {{csrf}}\n\
         \x20 csrf GET /login html _token\n\
         \x20 login POST /login multipart _token={{csrf}} username=admin password=pw1\n\
         \x20 token cookie sid\n\
         \x20 csrf GET /bootstrap json csrfToken\n\
         \x20 write POST /api/items {{\"title\":\"{{v}}\"}}\n\
         \x20 sid json id\n\
         \x20 read /api/items/{{sid}}\n\
         resource r3 http {a}\n\
         \x20 csrf /login html _token\n\
         \x20 login POST /login multipart _token={{csrf}} username=admin password=pw1\n\
         \x20 token cookie sid\n\
         \x20 csrf / cookie XSRF-TOKEN\n\
         \x20 write POST /form/items form _csrf={{csrf}}&title={{v}}\n\
         \x20 sid json id\n\
         \x20 read /api/items/{{sid}}\n"
    );
    let p = Plan::parse(&plan).unwrap();
    let c2 = &p.resources[0].csrf;
    assert_eq!(c2.len(), 2);
    assert!(!c2[0].after_login && c2[1].after_login);
    assert_eq!(c2[0].from, CsrfFrom::Html("_token".into()));
    assert_eq!(c2[1].from, CsrfFrom::Json("csrfToken".into()));
    assert_eq!(p.resources[1].csrf[0].method, "GET");
    let (c, out) = init(&dir, "forms", &plan);
    assert_eq!(c, 0, "{out}\n{:?}", log.lock().unwrap());
    assert!(out.contains("r2 takes a write and shows it"), "{out}");
    assert!(out.contains("r3 takes a write and shows it"), "{out}");
    // the session: the sign-in's cookie, then the pages' cookies
    let session = std::fs::read_to_string(dir.join("forms/state/r3.session")).unwrap();
    assert!(session.starts_with("Cookie\tsid=s"), "{session}");
    assert!(session.contains("; pre=p"), "{session}");
    // a new sign-in (the session is gone after a restart) takes a new token
    let r = &p.resources[0];
    std::fs::remove_file(dir.join("forms/state/r2.session")).unwrap();
    let o = write_item(r, "r2-9");
    let Outcome::Ack(sid) = o else {
        panic!("{o:?}")
    };
    assert!(matches!(read_item(r, &r.addr, "r2-9", &sid), Found::Yes));

    // the plan's errors
    let e = Plan::parse(&format!(
        "resource r4 http {a}\n  csrf GET /x yaml t\n  login POST /l {{}}\n  token auto\n  write POST /x {{}}\n  read /x\n"
    ))
    .unwrap_err();
    assert!(e.contains("csrf [<METHOD>] /<path>"), "{e}");
    let e = Plan::parse(&format!(
        "resource r4 http {a}\n  csrf /x json t\n  write POST /x {{}}\n  read /x\n"
    ))
    .unwrap_err();
    assert!(e.contains("with a `login` line"), "{e}");

    // the HTML reader
    let page = "<head><meta name=\"csrf-token\" content=\"m-1\"><meta name='x' content=y></head>\
                <input data-value=\"no\" value=\"v-2\" name=\"authenticity_token\" type=hidden>";
    assert_eq!(
        steps::html_value(page, "csrf-token").as_deref(),
        Some("m-1")
    );
    assert_eq!(steps::html_value(page, "x").as_deref(), Some("y"));
    assert_eq!(
        steps::html_value(page, "authenticity_token").as_deref(),
        Some("v-2")
    );
    assert_eq!(steps::html_value(page, "none"), None);
    // a multipart body of a request line
    let (b, ct) = steps::multipart("multipart username=a password=pw", "setup").unwrap();
    let b = String::from_utf8(b).unwrap();
    assert!(ct.starts_with("multipart/form-data; boundary=hydodrive"));
    assert_eq!(part(&b, "password").as_deref(), Some("pw"));
    assert!(steps::multipart("{\"a\":1}", "setup").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
