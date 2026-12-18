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
  if [ -n "${FAIL_BOOT:-}" ]; then
    echo "console of the boot" > "$2/boot.log"
    mkdir -p "$2/worker-0.logs"
    echo "rails: cannot allocate memory" > "$2/worker-0.logs/rails.log"
    echo "RESULT boot fp=00000000000000b0 wfp=00000000000000b0 secs=0.1 stops=5 typed=1 inh=0000000000000000 verdict=HYDO-ORACLE: ERROR service start (rails)" > "$2/../worker-0.boot.result"
    exit 1
  fi
  echo "READY boot_secs=0.1"
  while read -r tag sched; do
    echo "console of $tag" > "$2/$tag.log"
    if [ "$tag" = first-run ] && [ -n "${RSS_KIB:-}" ]; then
      echo "{\"accounts\": [{\"at\": \"end\", \"services\": [{\"service\": \"db\", \"rss_kib\": $RSS_KIB}]}]}" > "$2/$tag.resources.json"
    fi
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
        self.explore_rss(args, fail_first, None)
    }

    /// [`T::explore`], with the first run's services measured at `rss_kib` KiB in its
    /// `resources.json`.
    fn explore_rss(
        &self,
        args: &[&str],
        fail_first: bool,
        rss_kib: Option<u64>,
    ) -> (i32, String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo"));
        match rss_kib {
            Some(k) => c.env("RSS_KIB", k.to_string()),
            None => c.env_remove("RSS_KIB"),
        };
        c.env_remove("FAIL_BOOT");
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

/// Milestone 456 (tentative number): with `--first-fit FILE` (`hydo onboard --auto`'s step 4), a
/// passing first run whose services need more guest RAM than FILE gives them stops the
/// exploration before its first schedule (Milestone 452's fit, decided before the faults). FILE
/// is not changed: `--auto` writes it. When the services fit, the exploration goes on.
#[test]
fn a_first_run_that_needs_more_ram_stops_before_the_exploration() {
    let t = T::new("fit");
    let y = "name: tw\nguest:\n  ram_mib: 1280   # a guess: 1024 MiB for the services\n\nservices: []\n";
    std::fs::write(t.dir.join("hydo.yaml"), y).unwrap();
    let mut args: Vec<&str> = ARGS.to_vec();
    args.extend(["--first-fit", "hydo.yaml"]);
    // 1,100 MiB of 1,280: the guest squeezed them, so their room doubles
    let (rc, out, err) = t.explore_rss(&args, false, Some(1_124_372));
    assert_eq!(rc, 6, "{out}{err}");
    assert!(out.contains("guest.ram_mib 1280 -> 2560"), "{out}");
    assert!(
        err.contains("passed (HYDO-ORACLE: OK invariants=1 held), and its caller stops before its first schedule"),
        "{err}"
    );
    let r = json(&t.dir.join("clean/result.json"));
    assert_eq!(r["verdict"]["kind"], "ok", "{r}");
    assert!(t.dir.join("clean/resources.json").is_file());
    assert!(!t.dir.join("out/exploration.json").exists());
    assert_eq!(std::fs::read_to_string(t.dir.join("hydo.yaml")).unwrap(), y);
    let fresh = || {
        let _ = std::fs::remove_dir_all(t.dir.join("out"));
        let _ = std::fs::remove_dir_all(t.dir.join("clean"));
    };
    fresh();
    // the second measure at that room: 300 MiB fit, and the exploration goes on
    let mut again: Vec<&str> = ARGS.to_vec();
    again.extend(["--first-fit-again", "hydo.yaml"]);
    let (rc, out, err) = t.explore_rss(&again, false, Some(307_200));
    assert_eq!(rc, 0, "{out}{err}");
    assert_eq!(
        json(&t.dir.join("out/exploration.json"))["summary"]["schedules"],
        3
    );
    fresh();
    // without --first-fit, no fit is decided
    let (rc, out, err) = t.explore_rss(&ARGS, false, Some(1_124_372));
    assert_eq!(rc, 0, "{out}{err}");
}

/// Milestone 456 (tentative number): when the worker's boot ends before S1, its boot's files are
/// `--first-run`'s folder, with the boot's verdict in `result.json`, so `hydo onboard --auto`
/// diagnoses it without booting `hydo run` again. The exploration stops with status 6.
#[test]
fn a_failed_boot_gives_the_first_runs_folder() {
    let t = T::new("bootfail");
    let o = Command::new(env!("CARGO_BIN_EXE_hydo"))
        .arg("explore")
        .args(ARGS)
        .current_dir(&t.dir)
        .env("HYDO_CLI_PLATFORM", "mac")
        .env("HYDO_SCRIPTED_ENGINE", t.dir.join("engine.sh"))
        .env("HYDO_HOME", t.dir.join("home"))
        .env("FAIL_BOOT", "1")
        .env_remove("HYDO_BACKEND")
        .output()
        .unwrap();
    let (out, err) = (
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr),
    );
    assert_eq!(o.status.code(), Some(6), "{out}{err}");
    let r = json(&t.dir.join("clean/result.json"));
    assert_eq!(r["verdict"]["kind"], "error", "{r}");
    assert!(
        r["verdict"]["text"]
            .as_str()
            .unwrap_or("")
            .contains("ERROR service start (rails)"),
        "{r}"
    );
    assert_eq!(
        std::fs::read_to_string(t.dir.join("clean/logs/rails.log")).unwrap(),
        "rails: cannot allocate memory\n"
    );
    assert_eq!(
        std::fs::read_to_string(t.dir.join("clean/one.log")).unwrap(),
        "console of the boot\n"
    );
    let elog = std::fs::read_to_string(t.dir.join("clean/engine.log")).unwrap();
    assert!(elog.contains("RESULT one fp=00000000000000b0"), "{elog}");
    assert!(
        err.contains("did not reach S1") || err.contains("the boot of worker 0"),
        "{err}"
    );
    assert!(!t.dir.join("out/exploration.json").exists());
}
