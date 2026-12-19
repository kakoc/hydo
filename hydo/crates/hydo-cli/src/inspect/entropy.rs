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

/// jitterentropy's start function, in every AWS-LC that has the source (`jent_entropy_init`,
/// `jent_entropy_init_ex`, and with AWS-LC's prefix `aws_lc_0_48_0_jent_entropy_init_ex`).
const JENT: &[u8] = b"jent_entropy_init";

/// Source paths that AWS-LC and its Rust crates leave in a program, also in a stripped one.
const AWS_LC: &[&[u8]] = &[b"aws-lc-sys-", b"aws-lc-rs-", b"/aws-lc/crypto/"];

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

/// What a program file carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carries {
    /// jitterentropy's functions in its symbols.
    Jitter,
    /// AWS-LC without symbols (a stripped program).
    AwsLc,
}

/// Whether the process ended by SIGABRT: its own signal, or a shell's status 134 (128 + 6) for
/// a child that did.
pub fn aborted(p: &ProcessEnd) -> bool {
    p.signal == Some(6) || (p.signal.is_none() && p.status == 134)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    let mut i = 0;
    while let Some(off) = hay[i..].iter().position(|&b| b == first) {
        let at = i + off;
        if hay[at + 1..].starts_with(rest) {
            return true;
        }
        i = at + 1;
    }
    false
}

/// What the ELF program `bytes` carries of AWS-LC's jitter source (None: an ELF file without
/// AWS-LC, or no ELF file).
pub fn carries(bytes: &[u8]) -> Option<Carries> {
    if !bytes.starts_with(b"\x7fELF") {
        return None;
    }
    if contains(bytes, JENT) {
        Some(Carries::Jitter)
    } else if AWS_LC.iter().any(|w| contains(bytes, w)) {
        Some(Carries::AwsLc)
    } else {
        None
    }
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

/// The program files a process end names, in the image's root tree `root`: the words of its
/// command, and for an image service its image's command in its own root (`/oci/<service>`,
/// `/etc/hydo/oci/<service>/image.json`). Each file once, at most 16.
pub fn programs(root: &Path, p: &ProcessEnd) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |f: Option<PathBuf>| {
        if let Some(f) = f {
            if !out.contains(&f) && out.len() < 16 {
                out.push(f);
            }
        }
    };
    for w in words(p.command.as_deref().unwrap_or("")).iter().take(8) {
        add(resolve(root, w));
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
/// with what it carries.
fn scan(files: &[PathBuf]) -> Option<(PathBuf, Carries)> {
    let mut aws = None;
    for f in files {
        let small = std::fs::metadata(f).is_ok_and(|m| m.len() <= MAX_BYTES);
        let Some(b) = small.then(|| std::fs::read(f).ok()).flatten() else {
            continue;
        };
        match carries(&b) {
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
    let h = &p.handle;
    let topic = "`hydo guide hazards`, \"Programs that gather entropy from the clock\"";
    Some(match (what, keyed) {
        (Carries::Jitter, false) => format!(
            "{h} aborted (SIGABRT) and its program {guest} carries AWS-LC's CPU jitter entropy \
             source (jitterentropy's jent_ functions): AWS-LC's jitter entropy failed in the \
             deterministic guest. Recent AWS-LC seeds its random generator from it at the first \
             use, also outside FIPS mode (rustls' default provider aws-lc-rs), and aborts \
             without a message when the source's start-up tests fail, as they do when each read \
             of the guest's clock moves it by the same step; set guest.clock_jitter: true in \
             hydo.yaml ({topic})"
        ),
        (Carries::AwsLc, false) => format!(
            "{h} aborted (SIGABRT) and its program {guest} carries AWS-LC (its symbols are \
             stripped): recent AWS-LC seeds its random generator from CPU jitter at the first \
             use, also outside FIPS mode, and aborts without a message when that source fails \
             in the deterministic guest; when the log names no other cause, set \
             guest.clock_jitter: true in hydo.yaml ({topic})"
        ),
        (_, true) => format!(
            "{h} aborted (SIGABRT) and its program {guest} carries AWS-LC, but the image has \
             guest.clock_jitter: true already, so AWS-LC's jitter source had varied clock reads; \
             look for another cause of the abort (hydo inspect stacks shows where the program \
             was before it)"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(contains(b"aab", b"ab") && !contains(b"a", b"ab"));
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
}
