//! Milestone 523 (tentative number): answers that refuse a write without a `4xx`. Some APIs
//! answer every request with `200` and say in the body that they refused it (`"success": false`,
//! `"status": "error"`, a JSON-RPC error); such a write is refused, not acknowledged. An app that
//! is not installed yet sends every request to its install page; the trial write says so instead
//! of waiting for an answer that never comes.

use hydo_drive::plan::Plan;
use hydo_drive::{body_refusal, write_item, Outcome};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

/// An HTTP server whose answer depends on the request's path.
fn server() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut b = vec![0u8; 8192];
            let n = s.read(&mut b).unwrap_or(0);
            let text = String::from_utf8_lossy(&b[..n]).to_string();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
            let (status, body, extra) = match path.as_str() {
                "/api/add.php" => (
                    "200 OK",
                    r#"{"success":false,"errorMessage":"the name is required"}"#,
                    "",
                ),
                "/api/v1/hardware" => (
                    "200 OK",
                    r#"{"status":"error","messages":{"name":["required"]},"payload":null}"#,
                    "",
                ),
                "/api/jsonrpc" => (
                    "200 OK",
                    r#"{"jsonrpc":"2.0","error":{"code":-32602,"message":"Invalid params"},"id":1}"#,
                    "",
                ),
                "/api/ok" => ("200 OK", r#"{"success":true,"id":7}"#, ""),
                "/answer/api/v1/question" => ("302 Found", "", "Location: /install\r\n"),
                // an install server that sends unknown routes to an error page, and its top
                // page to the install page
                "/answer/api/v1/answer" => ("302 Found", "", "Location: /50x\r\n"),
                "/" => ("302 Found", "", "Location: /install\r\n"),
                "/api/moved" => ("301 Moved Permanently", "", "Location: /api/v2/moved\r\n"),
                _ => ("404 Not Found", "{}", ""),
            };
            let _ = s.write_all(
                format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });
    a
}

fn write(addr: &str, path: &str) -> Outcome {
    let p = Plan::parse(&format!(
        "resource r0 http {addr}\n  write POST {path} {{\"name\":\"{{v}}\"}}\n  sid client\n  read /api/items/{{id}}\n"
    ))
    .unwrap();
    write_item(&p.resources[0], "r0-1")
}

#[test]
fn a_refusal_in_a_200_answer_is_no_acknowledgement() {
    let a = server();
    for (path, why) in [
        ("/api/add.php", "\"success\": false"),
        ("/api/v1/hardware", "\"status\": \"error\""),
        ("/api/jsonrpc", "a JSON-RPC error"),
    ] {
        match write(&a, path) {
            Outcome::Fail(e) => assert!(
                e.contains(&format!("200 with a refusal in its body ({why})")),
                "{path}: {e}"
            ),
            other => panic!("{path}: {other:?}"),
        }
    }
    assert_eq!(write(&a, "/api/ok"), Outcome::Ack("r0-1".into()));
}

#[test]
fn a_redirect_to_the_install_page_names_the_install_step() {
    let a = server();
    match write(&a, "/answer/api/v1/question") {
        Outcome::Fail(e) => assert!(
            e.contains(
                "the app answers 302 with its install page (/install): it needs its install step"
            ),
            "{e}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_redirect_elsewhere_reads_the_top_page() {
    let a = server();
    match write(&a, "/answer/api/v1/answer") {
        Outcome::Fail(e) => assert!(
            e.contains(
                "302 to /50x, and its top page answers 302 with its install page (/install)"
            ),
            "{e}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn bodies_that_refuse_and_bodies_that_do_not() {
    for (body, want) in [
        (r#"{"success":false}"#, Some("\"success\": false")),
        (r#"{"ok":false,"error":"x"}"#, Some("\"ok\": false")),
        (r#"{"status":"FAILED"}"#, Some("\"status\": \"FAILED\"")),
        (
            r#"{"errors":[{"message":"no"}],"data":null}"#,
            Some("\"errors\" without \"data\""),
        ),
        (r#"{"jsonrpc":"2.0","result":[5],"id":1}"#, None),
        (r#"{"status":"success","payload":{"id":3}}"#, None),
        (r#"{"error":null,"data":{"id":1}}"#, None),
        (r#"{"errors":[],"data":{"id":1}}"#, None),
        (r#"{"success":true}"#, None),
        (r#"[{"success":false}]"#, None),
        ("not json", None),
    ] {
        assert_eq!(body_refusal(body).as_deref(), want, "{body}");
    }
}
