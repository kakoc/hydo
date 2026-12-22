//! The exit statuses that a script reads (Milestone 506; `hydo guide workflow`, "Exit statuses").
//! Status 1 means only that a system broke a property: `hydo run` exits with its verdict's status
//! (0 OK, 1 VIOLATION, 2 ERROR), and every stop before an answer is 2, in `hydo run`, `hydo
//! repro` and `hydo explore` alike. A run's verdict needs an engine, so the verdicts' statuses
//! are proven on real runs (docs/HISTORY.md, Milestone 506) and by the unit tests of
//! `runs::status`; these tests cover the stops. The scripted engine (`HYDO_SCRIPTED_ENGINE`)
//! stands in for the explorer's engine.

use std::path::PathBuf;
use std::process::Command;

/// Every run passes, and with `CRASH` set its console declares a history check that the checker
/// cannot read (`HYDO-CHECK-FINAL` with a number in place of an object), which stops the
/// explorer after its first schedule.
const ENGINE: &str = r#"#!/bin/sh
set -eu
case $1 in
serve)
  echo "READY boot_secs=0.1"
  while read -r tag sched; do
    : > "$2/$tag.log"
    if [ -f "$2/../../crash" ] || [ -f "$2/../crash" ]; then
      printf 'HYDO-CHECK {"id": "c", "type": "register"}\nHYDO-CHECK-FINAL 5\n' > "$2/$tag.log"
    fi
    echo "RESULT $tag fp=0000000000000001 wfp=0 secs=0.1 verdict=HYDO-ORACLE: OK invariants=1 held"
  done;;
one)
  : > "$2/one.log"
  echo "RESULT one fp=0000000000000001 wfp=0 secs=0.1 verdict=HYDO-ORACLE: OK invariants=1 held";;
esac
"#;

struct T {
    dir: PathBuf,
}

impl T {
    fn new(name: &str) -> T {
        let dir = std::env::temp_dir().join(format!("hydo-exit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let e = dir.join("engine.sh");
        std::fs::write(&e, ENGINE).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&e, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("db-arm64.cpio.gz"), "a stand-in image\n").unwrap();
        T { dir }
    }

    /// The exit status, stdout and stderr of `hydo <args>` on the Mac's command line.
    fn hydo(&self, args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo"));
        c.args(args)
            .current_dir(&self.dir)
            .env("HYDO_CLI_PLATFORM", "mac")
            .env("HYDO_SCRIPTED_ENGINE", self.dir.join("engine.sh"))
            .env("HYDO_HOME", self.dir.join("home"))
            .env_remove("HYDO_BACKEND")
            .env_remove("HYDO_RUN_EXIT_ZERO")
            .env_remove("HYDO_STOP_STATUS");
        for (k, v) in env {
            c.env(k, v);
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

/// `hydo run` that stops before a verdict exits 2, never 1 (a VIOLATION): a wrong number of
/// arguments, a missing image, an option without its value. `--exit-zero` and
/// `HYDO_RUN_EXIT_ZERO` keep these stops at 2: only a finished run exits 0 with them.
#[test]
fn a_run_that_stops_before_its_verdict_exits_2() {
    let t = T::new("run");
    for env in [&[][..], &[("HYDO_RUN_EXIT_ZERO", "1")][..]] {
        for args in [
            &["run"][..],
            &["run", "db-arm64.cpio.gz", "a", "b"],
            &["run", "missing-arm64.cpio.gz", "disk=none | run"],
            &["run", "--image"],
            &[
                "run",
                "--exit-zero",
                "missing-arm64.cpio.gz",
                "disk=none | run",
            ],
            &[
                "run",
                "db-arm64.cpio.gz",
                "disk=none | run",
                "--run-limit",
                "0",
            ],
        ] {
            let (rc, out, err) = t.hydo(args, env);
            assert_eq!(rc, 2, "{args:?} {env:?}: {out}{err}");
        }
    }
    // the help names the statuses and the opt-out
    let (rc, out, _) = t.hydo(&["run", "--help"], &[]);
    assert_eq!(rc, 0);
    assert!(
        out.contains("0 when it is OK, 1 when it is a VIOLATION")
            && out.contains("--exit-zero")
            && out.contains("HYDO_RUN_EXIT_ZERO=1"),
        "{out}"
    );
}

/// `hydo repro` that cannot answer exits 2: its status 1 is a run that did not come out as
/// recorded.
#[test]
fn a_repro_that_cannot_answer_exits_2() {
    let t = T::new("repro");
    for args in [
        &["repro"][..],
        &["repro", "--regressions", "missing-arm64.cpio.gz"],
        &["repro", "missing-arm64.cpio.gz", "disk=none | run"],
    ] {
        let (rc, out, err) = t.hydo(args, &[]);
        assert_eq!(rc, 2, "{args:?}: {out}{err}");
    }
}

/// `hydo explore` exits 0 when it ran, 2 for a wrong option, 5 when it refused before its first
/// schedule, and 2 (1 before Milestone 506) when it stopped after its first schedule.
#[test]
fn an_exploration_that_stops_after_its_first_schedule_exits_2() {
    let t = T::new("explore");
    let base = ["explore", "--image", "db-arm64.cpio.gz", "--seeds", "1-2"];
    let with = |more: &[&'static str]| -> Vec<&str> {
        base.iter().copied().chain(more.iter().copied()).collect()
    };
    let (rc, out, err) = t.hydo(&with(&["--out", "ran", "--json"]), &[]);
    assert_eq!(rc, 0, "{out}{err}");
    let (rc, out, err) = t.hydo(&with(&["--no-such-option", "--json"]), &[]);
    assert_eq!(rc, 2, "{out}{err}");
    let (rc, out, err) = t.hydo(
        &["explore", "--image", "missing-arm64.cpio.gz", "--json"],
        &[],
    );
    assert_eq!(rc, 5, "{out}{err}");
    std::fs::create_dir_all(t.dir.join("stopped")).unwrap();
    std::fs::write(t.dir.join("stopped/crash"), "").unwrap();
    let (rc, out, err) = t.hydo(&with(&["--out", "stopped", "--json"]), &[]);
    assert!(err.contains("history checks of"), "{out}{err}");
    assert_eq!(rc, 2, "{out}{err}");
}

/// Milestone 520: a command that checks nothing never exits 1. Its stops (a missing file, a
/// step that a person must fix) exit 2, and `HYDO_STOP_STATUS=1` gives back the 1 of hydo 0.14.
/// A command that checks something keeps 1 for its check and exits 2 when it stops.
#[test]
fn a_command_that_checks_nothing_exits_2_when_it_stops() {
    let t = T::new("stops");
    std::fs::create_dir_all(t.dir.join("empty")).unwrap();
    std::fs::write(t.dir.join("history.jsonl"), "not a history\n").unwrap();
    let stops: &[&[&str]] = &[
        &["build", "missing.yaml"],
        &["build", "missing.yaml", "--check"],
        &["compose", "missing-compose.yaml"],
        &["onboard", "empty", "--auto"],
        &["findings", "record", "missing-dir"],
        &["report", "missing-dir"],
        &["ci", "accept", "f1:x:1"],
        &["stats", "missing-dir"],
        &["save", "missing-dir"],
        &[
            "explore",
            "--merge",
            "missing-a",
            "missing-b",
            "--out",
            "merged",
        ],
        &["repro", "missing-dir"],
        &["compare-versions", "--images", "missing-arm64.cpio.gz"],
    ];
    let mut old = Vec::new();
    for args in stops {
        let (rc, out, err) = t.hydo(args, &[]);
        assert_eq!(rc, 2, "{args:?}: {out}{err}");
        let (rc, out, err) = t.hydo(args, &[("HYDO_STOP_STATUS", "1")]);
        assert!(rc == 1 || rc == 2, "{args:?}: {out}{err}");
        old.push((args.join(" "), rc));
    }
    // the stops that exited 1 in hydo 0.14 do so again with the opt-out
    for want in [
        "build missing.yaml",
        "compose missing-compose.yaml",
        "onboard empty --auto",
        "findings record missing-dir",
        "explore --merge missing-a missing-b --out merged",
        "repro missing-dir",
    ] {
        assert!(
            old.iter().any(|(a, rc)| a == want && *rc == 1),
            "{want}: {old:?}"
        );
    }
    // a wrong option keeps its own status 2 with the opt-out
    let (rc, out, err) = t.hydo(
        &[
            "explore",
            "--image",
            "db-arm64.cpio.gz",
            "--fail-on",
            "nothing",
        ],
        &[("HYDO_STOP_STATUS", "1")],
    );
    assert_eq!(rc, 2, "{out}{err}");
    // the help of explore and onboard name the statuses
    let (_, out, _) = t.hydo(&["explore", "--help"], &[]);
    assert!(out.contains("1 when --fail-on found a"), "{out}");
    let (_, out, _) = t.hydo(&["onboard", "--help"], &[]);
    assert!(out.contains("and 2 when a step stopped"), "{out}");
}
