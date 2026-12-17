//! Milestone 449: a line sent to an engine program that has ended is an error of the send, also on
//! macOS, with SIGPIPE's default action in force as the `hydo` command has it. Before, macOS sent
//! the signal to the process, and an exploration ended with exit status 141 when a person stopped
//! one engine (campaign O, Wiki.js on the Mac; open item 224). This test is a program of its own:
//! a SIGPIPE ends it, and the test fails.

use hydo_engine::link::{no_sigpipe, TextLink};
use std::io::BufReader;
use std::process::{Command, Stdio};

#[test]
fn a_send_to_an_engine_that_ended_fails_without_sigpipe() {
    // SAFETY: the signal's default action, as the `hydo` command sets it at its start
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    // an engine program that ends at once, as one that a person stopped
    let mut child = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sh starts");
    let stdin = child.stdin.take().expect("piped stdin");
    no_sigpipe(&stdin);
    let stdout = child.stdout.take().expect("piped stdout");
    child.wait().expect("sh ends");
    let mut link = TextLink::new(BufReader::new(stdout), stdin);
    // the pipe's buffer may take the first lines: write until the reader's end shows
    let mut failed = false;
    for _ in 0..10_000 {
        if link.send_line(&"x".repeat(1000)).is_err() {
            failed = true;
            break;
        }
    }
    assert!(failed, "a send to an ended engine failed");
}
