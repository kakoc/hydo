//! `hydo explore --first-run S --first-out DIR` (Milestone 453, tentative number): `hydo onboard
//! --auto` runs its run without faults on the exploration's first worker, so the guest boots and
//! provisions once for the run and the exploration, where `hydo run` and the exploration each did
//! it before. The run's folder is the one `hydo run --out DIR` makes, and the exploration goes on
//! only when the run passed. The scripted engine (`HYDO_SCRIPTED_ENGINE`) stands in for the
//! engine.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The engine: every run passes, but the run of `--first-run` fails when `FAIL_FIRST` is set.
const ENGINE: &str = r#"#!/bin/sh
set -eu
case $1 in
serve)
  echo "READY boot_secs=0.1"
  while read -r tag sched; do
    echo "console of $tag" > "$2/$tag.log"
    if [ "$tag" = first-run ] && [ -n "${FAIL_FIRST:-}" ]; then
      echo "RESULT $tag fp=00000000000000f1 wfp=0 secs=0.1 verdict=HYDO-ORACLE: VIOLATION [x] the first run failed"
    else
      echo "RESULT $tag fp=0000000000000001 wfp=0 secs=0.1 verdict=HYDO-ORACLE: OK invariants=1 held"
    fi
  done;;
one)
  echo "console of one" > "$2/one.log"
  echo "RESULT one fp=0000000000000001 wfp=0 secs=0.1 verdict=HYDO-ORACLE: OK invariants=1 held";;
esac
"#;

struct T {
    dir: PathBuf,
}

impl T {
    fn new(name: &str) -> T {
        let dir =
            std::env::temp_dir().join(format!("hydo-first-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let e = dir.join("engine.sh");
        std::fs::write(&e, ENGINE).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&e, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("db-arm64.cpio.gz"), "a stand-in image\n").unwrap();
        T { dir }
    }

    /// The exit status, stdout and stderr of `hydo explore <args>`.
    fn explore(&self, args: &[&str], fail_first: bool) -> (i32, String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo"));
        c.arg("explore")
            .args(args)
            .current_dir(&self.dir)
            .env("HYDO_CLI_PLATFORM", "mac")
            .env("HYDO_SCRIPTED_ENGINE", self.dir.join("engine.sh"))
            .env("HYDO_HOME", self.dir.join("home"))
            .env_remove("HYDO_BACKEND");
        if fail_first {
            c.env("FAIL_FIRST", "1");
        } else {
            c.env_remove("FAIL_FIRST");
        }
        let o = c.output().unwrap();
        (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    }
}

impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p:?}: {e}")))
        .unwrap()
}

const ARGS: [&str; 10] = [
    "--image",
    "db-arm64.cpio.gz",
    "--first-run",
    "disk=none | run",
    "--first-out",
    "clean",
    "--seeds",
    "1-3",
    "--out",
    "out",
];

/// A first run that passes: its folder is a run folder with the run's console and result, and
/// the exploration goes on with its own schedules, which do not count the first run.
#[test]
fn a_passing_first_run_is_a_run_folder_and_the_exploration_goes_on() {
    let t = T::new("pass");
    let (rc, out, err) = t.explore(&ARGS, false);
    assert_eq!(rc, 0, "{out}{err}");
    let r = json(&t.dir.join("clean/result.json"));
    assert_eq!(r["verdict"]["kind"], "ok", "{r}");
    assert_eq!(r["schedule"], "disk=none | run", "{r}");
    assert_eq!(r["fingerprints"]["fp"], "0000000000000001", "{r}");
    assert_eq!(
        std::fs::read_to_string(t.dir.join("clean/one.log")).unwrap(),
        "console of first-run\n"
    );
    let elog = std::fs::read_to_string(t.dir.join("clean/engine.log")).unwrap();
    assert!(elog.contains("RESULT one fp=0000000000000001"), "{elog}");
    assert!(out.contains("hydo: run directory clean"), "{out}");
    let doc = json(&t.dir.join("out/exploration.json"));
    assert_eq!(doc["summary"]["schedules"], 3, "{doc}");
    // no event of the first run (the start record names the options, `--first-run` among them)
    let events = std::fs::read_to_string(t.dir.join("out/events.jsonl")).unwrap();
    assert!(!events.contains(r#""tag":"first-run""#), "{events}");
    let left: Vec<String> = std::fs::read_dir(t.dir.join("out/consoles"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("first-run"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A first run that fails: its folder holds the failed run, and the exploration stops before its
/// first schedule with status 6 and no report.
#[test]
fn a_failing_first_run_stops_the_exploration() {
    let t = T::new("fail");
    let (rc, out, err) = t.explore(&ARGS, true);
    assert_eq!(rc, 6, "{out}{err}");
    let r = json(&t.dir.join("clean/result.json"));
    assert_eq!(r["verdict"]["kind"], "violation", "{r}");
    assert!(
        err.contains("the exploration stops before its first schedule"),
        "{err}"
    );
    assert!(!t.dir.join("out/exploration.json").exists());
    assert!(!t.dir.join("out/report.md").exists());
}

/// `--first-run` goes with `--first-out`.
#[test]
fn the_first_run_needs_its_folder() {
    let t = T::new("alone");
    let (rc, out, err) = t.explore(
        &[
            "--image",
            "db-arm64.cpio.gz",
            "--first-run",
            "disk=none | run",
            "--out",
            "out",
        ],
        false,
    );
    assert_eq!(rc, 2, "{out}{err}");
    assert!(err.contains("--first-run: goes with --first-out"), "{err}");
}
