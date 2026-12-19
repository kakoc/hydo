//! Milestone 481 (tentative number): a program that aborted (SIGABRT, status 134) and carries
//! AWS-LC's CPU jitter entropy source (jitterentropy).
//!
//! Recent AWS-LC seeds its random generator from CPU jitter at the first use, also outside FIPS
//! mode (Rust's `aws-lc-rs`, rustls' default crypto provider, without its `fips` feature). The
//! source times short pieces of work with the clock and tests the differences when it starts.
//! Each read of the guest's clock moves it by the same step, so the tests fail, and AWS-LC calls
//! `abort()` without printing anything. The service's log then ends without a word of the cause.
//!
//! A stack at the exit would show the jitter source's frames, but the host sees a process's end
//! only at the first stop after it, when the process is gone, so a replay reaches no stop inside
//! the abort. The diagnosis looks at the program's file in the image's root tree beside the image
//! instead (the tree that `hydo inspect stacks` reads the programs from): jitterentropy's
//! functions (`jent_`, with AWS-LC's version prefix) in its symbols, or, in a stripped program,
//! AWS-LC's own source paths. This reads only the host's files and costs one read of each named
//! program.

use hydo_results::ProcessEnd;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub use hydo_build::entropy::Carries;

/// The directories a bare program name is looked up in, in a root.
const PATH_DIRS: &[&str] = &[
    "usr/local/sbin",
    "usr/local/bin",
    "usr/sbin",
    "usr/bin",
    "sbin",
    "bin",
];

/// The largest program file the check reads.
const MAX_BYTES: u64 = 1 << 30;

/// The largest script whose programs the check reads (Milestone 489, tentative number): a
/// workload command or the command of a service that is a shell script.
const MAX_SCRIPT: u64 = 256 << 10;

/// Whether the process ended by SIGABRT: its own signal, or a shell's status 134 (128 + 6) for
/// a child that did.
pub fn aborted(p: &ProcessEnd) -> bool {
    p.signal == Some(6) || (p.signal.is_none() && p.status == 134)
}

/// The words of a command line, with simple quotes removed.
fn words(cmd: &str) -> Vec<String> {
    cmd.split_whitespace()
        .map(|w| w.trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|w| !w.is_empty() && !w.starts_with('-') && !w.contains('='))
        .collect()
}

/// The file of the program `word` in `root`: an absolute path, or a bare name in the usual
/// directories.
fn resolve(root: &Path, word: &str) -> Option<PathBuf> {
    let cands: Vec<PathBuf> = if word.starts_with('/') {
        vec![root.join(word.trim_start_matches('/'))]
    } else if word.contains('/') {
        return None;
    } else {
        PATH_DIRS.iter().map(|d| root.join(d).join(word)).collect()
    };
    cands.into_iter().find(|c| c.is_file())
}

/// The programs a script names (Milestone 489, tentative number): the words of its text that are
/// absolute paths, and the first word of each line, at most 32. A workload's command is a shell
/// script of the image (or its text), and the programs it starts are named in it.
fn script_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let ws = words(line);
        for (i, w) in ws.iter().enumerate() {
            let w = w.trim_end_matches(';').to_string();
            if (i == 0 || w.starts_with('/')) && !out.contains(&w) && out.len() < 32 {
                out.push(w);
            }
        }
    }
    out
}

/// The text of `f` when it is a script (not an ELF program) of at most [`MAX_SCRIPT`] bytes.
fn script_text(f: &Path) -> Option<String> {
    let small = std::fs::metadata(f).is_ok_and(|m| m.len() <= MAX_SCRIPT);
    let b = small.then(|| std::fs::read(f).ok()).flatten()?;
    if b.starts_with(b"\x7fELF") {
        return None;
    }
    String::from_utf8(b).ok()
}

/// The program files a process end names, in the image's root tree `root`: the words of its
/// command, and for an image service its image's command in its own root (`/oci/<service>`,
/// `/etc/hydo/oci/<service>/image.json`). Since Milestone 489 (tentative number) a command that
/// is a script (a workload's command, a service started by a shell script) gives the programs
/// that its text names too. Each file once, at most 16.
pub fn programs(root: &Path, p: &ProcessEnd) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |f: Option<PathBuf>| {
        if let Some(f) = f {
            if !out.contains(&f) && out.len() < 16 {
                out.push(f);
            }
        }
    };
    let cmd = p.command.as_deref().unwrap_or("");
    let mut ws: Vec<String> = words(cmd).into_iter().take(8).collect();
    if cmd.contains('\n') {
        // the text of a script itself (`sh -c '...'`)
        ws.extend(script_words(cmd));
    }
    for w in &ws {
        let f = resolve(root, w);
        if let Some(t) = f.as_deref().and_then(script_text) {
            for sw in script_words(&t) {
                add(resolve(root, &sw));
            }
        }
        add(f);
    }
    let svc = p.handle.as_str();
    if !svc.is_empty() && !svc.contains('/') && !svc.contains("..") {
        let rec = root.join("etc/hydo/oci").join(svc).join("image.json");
        if let Some(v) = std::fs::read_to_string(rec)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            let tree = v
                .get("shares_tree_of")
                .and_then(Value::as_str)
                .unwrap_or(svc)
                .to_string();
            let own = root.join("oci").join(tree);
            let cmd = v
                .get("effective")
                .and_then(|e| e.get("command"))
                .and_then(Value::as_str)
                .unwrap_or("");
            for w in words(cmd).iter().take(8) {
                add(resolve(&own, w));
            }
        }
    }
    out
}

/// The first of `files` that carries the jitter source, else the first that carries AWS-LC,
/// with what it carries. Go's FIPS mode is not looked for here: it panics with its own message,
/// which the known hazards name.
fn scan(files: &[PathBuf]) -> Option<(PathBuf, Carries)> {
    let mut aws = None;
    for f in files {
        if !std::fs::metadata(f).is_ok_and(|m| m.len() <= MAX_BYTES) {
            continue;
        }
        match hydo_build::entropy::scan_file(f, false) {
            Some(Carries::Jitter) => return Some((f.clone(), Carries::Jitter)),
            Some(Carries::AwsLc) if aws.is_none() => aws = Some((f.clone(), Carries::AwsLc)),
            _ => {}
        }
    }
    aws
}

/// Whether a log's text names a cause of an abort itself: a Rust panic, an assertion, or
/// AWS-LC's own message in FIPS mode (which [`super::diagnose`]'s known hazards name).
fn log_names_a_cause(log: &str) -> bool {
    let l = log.to_ascii_lowercase();
    [
        "panicked at",
        "assertion",
        "fatal",
        "cpu jitter entropy rng initialization failed",
    ]
    .iter()
    .any(|w| l.contains(w))
}

/// The cause to name for a process end `p` of a run whose image's root tree is `root`, with the
/// log of `p`'s service when the run kept one: None unless `p` aborted, its log names no cause,
/// and one of its programs carries AWS-LC.
pub fn cause(root: &Path, p: &ProcessEnd, log: Option<&str>) -> Option<String> {
    if !aborted(p) || log.is_some_and(log_names_a_cause) {
        return None;
    }
    if p.output.as_deref().is_some_and(log_names_a_cause) {
        return None;
    }
    let (file, what) = scan(&programs(root, p))?;
    let guest = format!(
        "/{}",
        file.strip_prefix(root).unwrap_or(&file).to_string_lossy()
    );
    let keyed =
        std::fs::read_to_string(root.join("etc/hydo/clock-jitter")).is_ok_and(|t| t.trim() == "on");
    // Milestone 489 (tentative number): a command whose child aborted (a workload's shell ends
    // with status 134) names the program its text starts
    let who = if p.signal.is_none() {
        format!(
            "{} ended with status 134 (a program it started aborted, SIGABRT), and the program \
             {guest} that it starts",
            p.handle
        )
    } else {
        format!("{} aborted (SIGABRT) and its program {guest}", p.handle)
    };
    let topic = "`hydo guide hazards`, \"Programs that gather entropy from the clock\"";
    Some(match (what, keyed) {
        (Carries::Jitter, false) => format!(
            "{who} carries AWS-LC's CPU jitter entropy \
             source (jitterentropy's jent_ functions): AWS-LC's jitter entropy failed in the \
             deterministic guest. Recent AWS-LC seeds its random generator from it at the first \
             use, also outside FIPS mode (rustls' default provider aws-lc-rs), and aborts \
             without a message when the source's start-up tests fail, as they do when each read \
             of the guest's clock moves it by the same step; set guest.clock_jitter: true in \
             hydo.yaml ({topic})"
        ),
        (Carries::AwsLc, false) => format!(
            "{who} carries AWS-LC (its symbols are \
             stripped): recent AWS-LC seeds its random generator from CPU jitter at the first \
             use, also outside FIPS mode, and aborts without a message when that source fails \
             in the deterministic guest; when the log names no other cause, set \
             guest.clock_jitter: true in hydo.yaml ({topic})"
        ),
        (Carries::GoFips, false) => return None,
        (_, true) => format!(
            "{who} carries AWS-LC, but the image has \
             guest.clock_jitter: true already, so AWS-LC's jitter source had varied clock reads; \
             look for another cause of the abort (hydo inspect stacks shows where the program \
             was before it)"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_build::entropy::carries;

    fn end(handle: &str, cmd: &str, status: u64, signal: Option<u64>) -> ProcessEnd {
        ProcessEnd {
            handle: handle.into(),
            command: Some(cmd.into()),
            status,
            signal,
            ..ProcessEnd::default()
        }
    }

    fn elf(body: &[u8]) -> Vec<u8> {
        let mut b = b"\x7fELF\x02\x01\x01".to_vec();
        b.extend_from_slice(&[0u8; 64]);
        b.extend_from_slice(body);
        b
    }

    #[test]
    fn a_program_file_is_read_for_the_jitter_source_and_aws_lc() {
        assert_eq!(
            carries(&elf(b"..aws_lc_0_48_0_jent_entropy_init_ex..")),
            Some(Carries::Jitter)
        );
        assert_eq!(
            carries(&elf(b"/cargo/registry/aws-lc-rs-1.20.0/src/ec.rs")),
            Some(Carries::AwsLc)
        );
        assert_eq!(carries(&elf(b"openssl RAND_bytes")), None);
        // a script that names the function is no program
        assert_eq!(carries(b"#!/bin/sh\necho jent_entropy_init\n"), None);
    }

    #[test]
    fn an_abort_is_a_sigabrt_or_a_shells_status_134() {
        assert!(aborted(&end("s", "x", 134, Some(6))));
        assert!(aborted(&end("s", "x", 134, None)));
        assert!(!aborted(&end("s", "x", 139, Some(11))));
        assert!(!aborted(&end("s", "x", 1, None)));
    }

    /// The image's root tree with a program at `path` whose bytes are `bytes`.
    fn root_with(name: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
        let r = std::env::temp_dir().join(format!("hydo-entropy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        for (p, b) in files {
            let f = r.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, b).unwrap();
        }
        r
    }

    #[test]
    fn a_silent_abort_of_a_program_with_the_jitter_source_names_the_key() {
        let r = root_with(
            "plain",
            &[("bin/signer", elf(b"aws_lc_0_48_0_jent_entropy_init_ex"))],
        );
        let p = end("signer", "/bin/signer --serve", 134, Some(6));
        let why = cause(&r, &p, Some("")).expect("a cause");
        assert!(why.contains("/bin/signer"), "{why}");
        assert!(why.contains("AWS-LC's jitter entropy failed in the deterministic guest"));
        assert!(why.contains("guest.clock_jitter: true"));
        // a bare name is looked up in the root's usual directories
        assert!(cause(&r, &end("signer", "signer", 134, None), None).is_some());
        // a log with a panic names its own cause
        assert!(cause(&r, &p, Some("thread 'main' panicked at src/main.rs:3")).is_none());
        // another signal is not this
        assert!(cause(&r, &end("signer", "/bin/signer", 139, Some(11)), None).is_none());
        // the image has the key already
        std::fs::create_dir_all(r.join("etc/hydo")).unwrap();
        std::fs::write(r.join("etc/hydo/clock-jitter"), "on\n").unwrap();
        let why = cause(&r, &p, None).unwrap();
        assert!(
            why.contains("has guest.clock_jitter: true already"),
            "{why}"
        );
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn an_image_services_program_is_found_in_its_own_root() {
        let r = root_with(
            "oci",
            &[
                (
                    "etc/hydo/oci/api/image.json",
                    br#"{"effective": {"command": "/usr/local/bin/api serve"}, "service": "api"}"#
                        .to_vec(),
                ),
                (
                    "oci/api/usr/local/bin/api",
                    elf(b"/registry/aws-lc-sys-0.48.0/aws-lc/crypto/fipsmodule/bcm.c"),
                ),
                ("oci/api/bin/sh", elf(b"busybox")),
            ],
        );
        let p = end("api", "/etc/hydo/oci/api/run", 134, Some(6));
        assert_eq!(programs(&r, &p), vec![r.join("oci/api/usr/local/bin/api")]);
        let why = cause(&r, &p, None).expect("a cause");
        assert!(why.contains("/oci/api/usr/local/bin/api"), "{why}");
        assert!(why.contains("its symbols are stripped"), "{why}");
        let _ = std::fs::remove_dir_all(&r);
    }

    /// Milestone 489 (tentative number): a workload whose shell ended with status 134 names the
    /// program that its script starts.
    #[test]
    fn a_workload_whose_program_aborted_names_the_program() {
        let script =
            b"#!/bin/sh\n# one step\ni=0\n/bin/rustlsrng > /tmp/o 2>&1\nexit $?\n".to_vec();
        let r = root_with(
            "workload",
            &[
                ("bin/rustlsrng", elf(b"aws_lc_0_48_0_jent_entropy_init_ex")),
                ("bin/sh", elf(b"busybox")),
                ("etc/hydo/wl.sh", script),
            ],
        );
        // the command is a script file of the image
        let p = end("workload", "timeout 300 /bin/sh /etc/hydo/wl.sh", 134, None);
        assert!(programs(&r, &p).contains(&r.join("bin/rustlsrng")));
        let why = cause(&r, &p, Some("")).expect("a cause");
        assert!(
            why.starts_with("workload ended with status 134 (a program it started aborted, SIGABRT), and the program /bin/rustlsrng that it starts carries AWS-LC's CPU jitter"),
            "{why}"
        );
        // the command is the script's text itself
        let p = end(
            "workload",
            "sh -c 'i=$HYDO_FROM\nwhile [ $i -lt 4 ]; do\n  /bin/rustlsrng > /tmp/o\ndone'",
            134,
            None,
        );
        assert!(cause(&r, &p, None).is_some_and(|w| w.contains("/bin/rustlsrng")));
        // a workload that ended with another status is not this
        assert!(cause(
            &r,
            &end("workload", "/bin/sh /etc/hydo/wl.sh", 1, None),
            None
        )
        .is_none());
        let _ = std::fs::remove_dir_all(&r);
    }
}
