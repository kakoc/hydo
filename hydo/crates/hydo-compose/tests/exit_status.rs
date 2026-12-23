//! Milestone 532: the libraries behind `hydo compose`, `hydo k8s` and `hydo fake` return hydo's
//! exit statuses themselves (`hydo guide workflow`, "Exit statuses"): 0 done, 2 a stop, and never
//! 1, because these commands check nothing. Before, they returned 1 for a stop, and only the
//! `hydo` command turned it into 2, so a program that called the library read 1.
//! `HYDO_STOP_STATUS=1` gives the stand-alone `hydo-compose` the status 1 of hydo 0.14 back.
//!
//! The opt-out is tested through the program, never by setting `hydo_compose::STOP_STATUS` here:
//! the other tests of this test program run in the same process and expect 2.

use crate::tmpdir::TmpDir;
use std::process::Command;

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_stop_of_each_library_returns_2() {
    let d = TmpDir::new(&format!("hydo-compose-status-{}", std::process::id()));
    let missing = d.join("nope.yaml").display().to_string();
    let out = d.join("hydo.yaml").display().to_string();
    // hydo compose: a Compose file that is not there
    assert_eq!(
        hydo_compose::main_clock(&args(&[&missing, "--out", &out, "--no-resolve"]), Some(0)),
        2
    );
    // hydo compose: a file that is no Compose file
    let not_compose = d.join("docker-compose.yml");
    std::fs::write(&not_compose, "name: x\n").unwrap();
    assert_eq!(
        hydo_compose::main_clock(
            &args(&[
                &not_compose.display().to_string(),
                "--out",
                &out,
                "--no-resolve"
            ]),
            Some(0)
        ),
        2
    );
    // hydo k8s: manifests that are not there
    assert_eq!(
        hydo_compose::k8s::main(&args(&[&missing, "--out", &out, "--no-resolve"]), Some(0)),
        2
    );
    // hydo fake: an OpenAPI document that is not there, and one that is no OpenAPI document
    assert_eq!(
        hydo_compose::openapi::main(&args(&["from-openapi", &missing])),
        2
    );
    let bad = d.join("api.yaml");
    std::fs::write(&bad, "just: text\n").unwrap();
    assert_eq!(
        hydo_compose::openapi::main(&args(&["from-openapi", &bad.display().to_string()])),
        2
    );
    // wrong options stay 2, and nothing was written
    assert_eq!(hydo_compose::main_clock(&args(&["--bogus"]), Some(0)), 2);
    assert!(!d.join("hydo.yaml").exists());
}

#[test]
fn the_program_keeps_status_1_with_hydo_stop_status_1() {
    let d = TmpDir::new(&format!("hydo-compose-status-env-{}", std::process::id()));
    let run = |env: &[(&str, &str)]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-compose"));
        c.args(["nope.yaml", "--no-resolve"])
            .current_dir(&*d)
            .env_remove("HYDO_STOP_STATUS");
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stderr).to_string(),
        )
    };
    let (rc, err) = run(&[]);
    assert_eq!(rc, Some(2), "{err}");
    assert!(err.starts_with("hydo-compose: "), "{err}");
    let (rc, err) = run(&[("HYDO_STOP_STATUS", "1")]);
    assert_eq!(rc, Some(1), "{err}");
}
