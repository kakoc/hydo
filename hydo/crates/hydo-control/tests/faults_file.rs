//! `guest.faults_file: true` (Milestone 415) on the scripted agent and engine: every command gets
//! `$HYDO_FAULTS`, the controller appends one line per fault and per end of one to that file and
//! prints the same line as a `HYDO-FAULT` report, a replay gives the same lines, and a power cut
//! carries the lines into the recovery boot. Without the key no command has the variable and no
//! line is written.

use crate::support;

use hydo_agent_proto::msg::Command;
use hydo_control::{Ending, Plan, RecoveryInputs};
use hydo_schedule::Schedule;
use support::Item;

const FILE: &str = "/tmp/hydo/faults";

fn plan(guest: &str) -> Plan {
    let text = format!(
        "name: kv\n{guest}services:\n  - name: kv\n    cmd: kv-server\n    ready: kv-ping\n\
         workload:\n  steps: 4\n  run: client\ninvariants:\n  - id: all.done\n    final: true\n    cmd: final-check\n"
    );
    let m = hydo_manifest::from_embedded(&text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    Plan::from_manifest(&m).unwrap()
}

/// Whether each command the controller started had `$HYDO_FAULTS`, as (handle, had it).
fn envs(items: &[Item]) -> Vec<(String, bool)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Send {
                cmd: Command::Spawn(s),
                ..
            } => Some((
                s.h.clone(),
                s.env
                    .iter()
                    .flatten()
                    .any(|e| e == &format!("HYDO_FAULTS={FILE}")),
            )),
            _ => None,
        })
        .collect()
}

fn writes_to_file(items: &[Item]) -> usize {
    items
        .iter()
        .filter(|i| matches!(i, Item::Send { cmd: Command::Write(w), .. } if w.path == FILE))
        .count()
}

fn records(t: &hydo_control::transcript::Transcript) -> Vec<String> {
    t.report_lines()
        .into_iter()
        .filter_map(|l| l.strip_prefix("HYDO-FAULT "))
        .map(str::to_string)
        .collect()
}

/// The kind, the target and the fields before the clocks of each line.
fn heads(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            l.split(" wall_before_ms=")
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

fn file_lines(c: &support::Conv) -> Vec<String> {
    c.fake
        .world_file(FILE)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn without_the_key_no_command_gets_the_file() {
    let p = plan("");
    assert!(!p.faults_file);
    let b = support::boot(&p, "kv").unwrap();
    let s = Schedule::parse("disk=none | run K=kv@1+1 T=2:-300").unwrap();
    let a = support::run_schedule(&b, &s).unwrap();
    assert!(envs(&a.run.items).iter().all(|(_, had)| !had));
    assert_eq!(writes_to_file(&a.run.items), 0);
    assert!(records(&a.run.fin.transcript).is_empty());
}

#[test]
fn each_fault_and_its_end_is_one_line_in_the_file_and_on_the_console() {
    let p = plan("guest:\n  faults_file: true\n");
    assert!(p.faults_file);
    let b = support::boot(&p, "kv").unwrap();
    let s = Schedule::parse("disk=none | run K=kv@1+1 T=3:-300 P=kv@2+1").unwrap();
    let a = support::run_schedule(&b, &s).unwrap();
    assert!(
        matches!(&a.run.fin.ending, Some(Ending::Verdict(v)) if v.starts_with("HYDO-ORACLE: OK")),
        "{:?}",
        a.run.fin.ending
    );
    let lines = file_lines(&a.run);
    assert_eq!(
        heads(&lines),
        [
            "kill kv boot=1 step=1",
            "restart kv boot=1 step=2",
            "pause kv boot=1 step=2",
            "resume kv boot=1 step=3",
            "clock guest boot=1 step=3 change_ms=-300000",
        ]
    );
    // the console has the same lines; a replay of the transcript gives the same run
    assert_eq!(records(&a.run.fin.transcript), lines);
    assert!(
        a.replay.records == a.run.fin.transcript.records,
        "the replay differs"
    );
    // the clock step's own clocks: the wall clock after it is 300 s before the one before it
    let field = |l: &str, k: &str| -> i64 {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix(&format!("{k}=")))
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("{k} in {l}"))
    };
    let c = &lines[4];
    let moved = field(c, "wall_after_ms") - field(c, "wall_before_ms");
    assert!((-305_000..=-295_000).contains(&moved), "{c}");
    assert!(field(c, "up_after_ms") >= field(c, "up_before_ms"), "{c}");
    // every command of the run had the variable: the workload's calls and the final check
    let e = envs(&a.run.items);
    assert!(e.iter().any(|(h, _)| h == "workload"), "{e:?}");
    assert!(e.iter().all(|(_, had)| *had), "{e:?}");
}

#[test]
fn a_power_cut_carries_the_lines_into_the_recovery_boot() {
    let p = plan("guest:\n  faults_file: true\n");
    let b = support::boot(&p, "kv").unwrap();
    let s = Schedule::parse("disk=cut dseed=1 | run K=kv@1+1 C=3").unwrap();
    let a = support::run_schedule(&b, &s).unwrap();
    assert!(matches!(a.run.fin.ending, Some(Ending::PowerCut { .. })));
    let first = file_lines(&a.run);
    assert_eq!(
        heads(&first),
        ["kill kv boot=1 step=1", "restart kv boot=1 step=2"]
    );
    // the run's controller and its transcript hand over the same lines and the cut's first half
    let inputs = a.inputs.clone().expect("a power cut's inputs");
    let from_t = RecoveryInputs::from_transcript(&a.run.fin.transcript).unwrap();
    assert_eq!((&inputs.faults, &inputs.cut), (&from_t.faults, &from_t.cut));
    assert_eq!(inputs.faults, first);
    let half = inputs.cut.clone().expect("the cut's first half");
    assert!(
        half.starts_with("cut guest boot=1 step=3 wall_before_ms="),
        "{half}"
    );
    // the recovery boot's file: the first boot's lines, then the cut, completed there
    let rec = a.recovery.as_ref().expect("a recovery boot");
    let lines = file_lines(rec);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[..2], first[..]);
    assert!(
        lines[2].starts_with(&format!("{half} wall_after_ms=")),
        "{lines:?}"
    );
    // the recovery's console prints only its own line: the host reads both consoles in order
    assert_eq!(records(&rec.fin.transcript), lines[2..]);
}
