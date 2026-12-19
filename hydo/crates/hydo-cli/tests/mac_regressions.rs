//! Milestone 484 (tentative number): engine regressions that boot the Mac engine.
//!
//! `mysql_copyup_starts` builds `hydo/onboard/examples-mac/mysql-copyup` (one MySQL 8.4 image
//! service whose data directories are `copy_up` mounts) and runs `disk=none dseed=1 | run`. On
//! the Mac engine of hydo 0.12.0 every run of such a project ended `ERROR ...: exit budget
//! exhausted` (Milestone 459: mysqld's loop on times() got no timer interrupt). The run must pass
//! with the fingerprint recorded at the fingerprint epoch 8 ([`FP`]). A change that moves it is a
//! change of the engine, the guest kernel or a default of the epoch: re-record it with the
//! examples (AGENTS.md, "Re-recording runs in batches").
//!
//! It boots VMs, so it runs only on an Apple Silicon Mac with a Mac release tree (the guest
//! kernels and programs) and no other VM of the Mac engine:
//!
//! ```text
//! HVM_RAM_SHARE=0 HYDO_TEST_MAC_RELEASE=<release tree> \
//!     HYDO_TEST_MAC_LOCK=<lock file> HYDO_TEST_MAC_WORK=<folder> \
//!     cargo test --release -p hydo --test it mac_regressions:: -- --ignored --nocapture
//! ```
//!
//! `HYDO_TEST_MAC_LOCK` names a file that every command that starts a VM holds with `lockf`, so
//! that VMs of other users of the Mac wait. `HYDO_TEST_MAC_WORK` keeps the fetched image between
//! runs (the temporary directory by default).

use std::path::{Path, PathBuf};
use std::process::Command;

/// The fingerprint of `disk=none dseed=1 | run` at the fingerprint epoch 8.
const FP: &str = "e5ad5803e76d3bd4";

/// The arm64 manifest of the official `mysql:8.4` image (MySQL 8.4.13).
const DIGEST: &str = "sha256:499bc21f390219c18d05b092c84d667bbcc1dcad282fbdf5a467b90e2cf092f6";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
}

/// `cmd` with `args`, under `lockf` on `HYDO_TEST_MAC_LOCK` when it is set.
fn locked(cmd: &Path, args: &[&str]) -> Command {
    match std::env::var("HYDO_TEST_MAC_LOCK") {
        Ok(l) if !l.is_empty() => {
            let mut c = Command::new("lockf");
            c.args(["-t", "10800", &l]).arg(cmd).args(args);
            c
        }
        _ => {
            let mut c = Command::new(cmd);
            c.args(args);
            c
        }
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

#[test]
#[ignore = "boots the Mac engine: HYDO_TEST_MAC_RELEASE=<release tree> ... -- --ignored"]
fn mysql_copyup_starts() {
    let release = PathBuf::from(
        std::env::var("HYDO_TEST_MAC_RELEASE").expect("HYDO_TEST_MAC_RELEASE: a Mac release tree"),
    );
    let work = std::env::var("HYDO_TEST_MAC_WORK")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("hydo-mac-regressions"));
    std::fs::create_dir_all(&work).unwrap();
    let image = work.join("mysql-8.4-arm64.docker.tar");
    if !image.is_file() {
        let st = Command::new(release.join("bin/hydo-fetch-image"))
            .args(["docker.io/library/mysql", DIGEST, "mysql:8.4"])
            .arg(&image)
            .status()
            .expect("hydo-fetch-image");
        assert!(st.success(), "hydo-fetch-image failed");
    }
    let proj = work.join("mysql-copyup");
    let _ = std::fs::remove_dir_all(&proj);
    copy_dir(
        &repo().join("hydo/onboard/examples-mac/mysql-copyup"),
        &proj,
    );
    std::fs::hard_link(&image, proj.join("mysql-8.4-arm64.docker.tar"))
        .or_else(|_| std::fs::copy(&image, proj.join("mysql-8.4-arm64.docker.tar")).map(|_| ()))
        .unwrap();
    let hydo = Path::new(env!("CARGO_BIN_EXE_hydo"));
    let out = proj.join("out");
    let build = locked(
        hydo,
        &[
            "build",
            proj.join("hydo.yaml").to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    )
    .env("HYDO_RELEASE_DIR", &release)
    .output()
    .expect("hydo build");
    assert!(
        build.status.success(),
        "hydo build: {}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let img = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with("-arm64.cpio.gz"))
        .expect("the built image");
    let run_dir = proj.join("run");
    let run = locked(
        hydo,
        &[
            "run",
            img.to_str().unwrap(),
            "disk=none dseed=1 | run",
            "--out",
            run_dir.to_str().unwrap(),
        ],
    )
    .env("HYDO_RELEASE_DIR", &release)
    .output()
    .expect("hydo run");
    let text = String::from_utf8_lossy(&run.stdout).into_owned();
    println!("{text}");
    let line = text
        .lines()
        .find(|l| l.starts_with("RESULT "))
        .unwrap_or_else(|| panic!("no RESULT: {}", String::from_utf8_lossy(&run.stderr)));
    let verdict = line
        .split_once(" verdict=")
        .map(|x| x.1)
        .unwrap_or_default();
    assert!(verdict.contains("OK invariants="), "{line}");
    assert!(line.contains(&format!(" fp={FP} ")), "{line}");
    let _ = std::fs::remove_dir_all(&proj);
}
