//! Milestone 428: a service's `ulimits:` set before its process's `exec`, and
//! `guest.violation_logs`, which reads the end of each service's log after a verdict that is not
//! OK. Without the keys the commands are the ones before, so no recorded transcript moves.

use crate::support::{self, Item};
use hydo_agent_proto::msg::Command;
use hydo_control::Plan;
use hydo_schedule::Schedule;

fn manifest(check: &str, extra: &str) -> String {
    format!(
        "name: m428-test
services:
  - name: n1
    cmd: node 1
    ready: ping 1
{extra}workload:
  steps: 2
  run: client
invariants:
  - id: all.done
    final: true
    cmd: {check}
"
    )
}

fn plan_of(text: &str) -> Plan {
    let m = hydo_manifest::from_embedded(text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    Plan::from_manifest(&m).unwrap()
}

/// (the verdicts, the reads of n1's log after the verdict, every command of the boot and the
/// run).
fn run(p: &Plan) -> (Vec<String>, Vec<Command>, Vec<Command>) {
    let b = support::boot(p, "m428").unwrap();
    let booted: Vec<Command> = b
        .boot
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Send { cmd, .. } => Some(cmd.clone()),
            _ => None,
        })
        .collect();
    let r = support::run_schedule(&b, &Schedule::parse("disk=none | run").unwrap()).unwrap();
    let items = &r.run.items;
    let verdicts: Vec<String> = items
        .iter()
        .filter_map(|it| match it {
            Item::Report { line, .. } if line.contains("HYDO-ORACLE:") => Some(line.clone()),
            _ => None,
        })
        .collect();
    let at = items
        .iter()
        .position(|it| matches!(it, Item::Report { line, .. } if line.contains("HYDO-ORACLE:")))
        .expect("a verdict");
    let sends = |from: usize| -> Vec<Command> {
        items[from..]
            .iter()
            .filter_map(|it| match it {
                Item::Send { cmd, .. } => Some(cmd.clone()),
                _ => None,
            })
            .collect()
    };
    let after: Vec<Command> = sends(at)
        .into_iter()
        .filter(|c| matches!(c, Command::Read(r) if r.path == p.layout.log_of("n1")))
        .collect();
    let mut all = booted;
    all.extend(sends(0));
    (verdicts, after, all)
}

#[test]
fn a_failed_verdict_reads_the_service_logs_only_with_violation_logs() {
    let failing = "HYDO_FAKE_NEEDS=gone final-check";
    for (key, check, want) in [
        (Some(true), failing, true),
        (None, failing, false),
        (Some(false), failing, false),
        (Some(true), "final-check", false),
    ] {
        let extra = match key {
            Some(b) => format!("guest:\n  violation_logs: {b}\n"),
            None => String::new(),
        };
        let p = plan_of(&manifest(check, &extra));
        assert_eq!(p.violation_logs, key);
        let (verdicts, after, _) = run(&p);
        let what = format!("violation_logs {key:?}, check {check}: {verdicts:?}");
        assert_eq!(!after.is_empty(), want, "{what}: {after:?}");
        if want {
            assert!(verdicts.iter().any(|v| v.contains("VIOLATION")), "{what}");
            // the size first, then the reads from the end
            let Command::Read(r) = &after[0] else {
                unreachable!()
            };
            assert_eq!((r.offset, r.max), (None, 0), "{what}");
        }
    }
}

#[test]
fn ulimits_are_set_before_the_services_exec() {
    let p = plan_of(&manifest(
        "final-check",
        "    ulimits: {nofile: 262144, nproc: {soft: 100, hard: 200}}\n",
    ));
    assert_eq!(
        p.services[0].ulimits,
        "{ ulimit -n 262144 && ulimit -u 200 && ulimit -S -u 100; } || exit 125; "
    );
    let (_, _, sends) = run(&p);
    let spawn = sends
        .iter()
        .find_map(|c| match c {
            Command::Spawn(s) if s.h == "n1" => Some(s.argv.join(" ")),
            _ => None,
        })
        .expect("n1's spawn");
    assert!(
        spawn.ends_with(
            "; { ulimit -n 262144 && ulimit -u 200 && ulimit -S -u 100; } || exit 125; exec node 1"
        ),
        "{spawn}"
    );
    // without the key the service starts as before
    let p = plan_of(&manifest("final-check", ""));
    assert_eq!(p.services[0].ulimits, "");
    let (_, _, sends) = run(&p);
    assert!(sends.iter().any(|c| matches!(c,
        Command::Spawn(s) if s.h == "n1" && s.argv.join(" ").ends_with("/etc/hydo/prelude.sh; exec node 1"))));
}
