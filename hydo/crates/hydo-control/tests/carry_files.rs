//! Milestone 528 (tentative number): a power cut carries the files of the run's folder that the
//! plan names (`Plan::carry`, the image's `/etc/hydo/carry`) into the recovery boot, which writes
//! them back before its services start. A plan without names sends the same commands as before
//! (the recorded transcripts of the other tests are the proof; here: no line and no listing).

use crate::support;

use hydo_agent_proto::msg::Command;
use hydo_control::{Ending, Plan};
use hydo_schedule::Schedule;
use support::Item;

fn plan() -> Plan {
    let mut p = support::plan_of("hydo/onboard/examples/redis/hydo.yaml").unwrap();
    p.workload_run = format!("{} # HYDO_FAKE_KEEP", p.workload_run);
    p
}

fn writes(items: &[Item]) -> Vec<(String, String, bool)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Send {
                cmd: Command::Write(w),
                ..
            } => Some((w.path.clone(), w.data.clone(), w.append == Some(true))),
            _ => None,
        })
        .collect()
}

fn listed(items: &[Item]) -> bool {
    items
        .iter()
        .any(|i| matches!(i, Item::Send { cmd: Command::Spawn(s), .. } if s.h == "carry-list"))
}

#[test]
fn a_power_cut_carries_the_named_files_into_the_recovery_boot() {
    let sched = Schedule::parse("disk=cut | run C=12").unwrap();
    // without names: no listing, no line, no write of the files in the recovery boot
    let p = plan();
    let b = support::boot(&p, "carry").unwrap();
    let off = support::run_schedule(&b, &sched).unwrap();
    assert!(matches!(off.run.fin.ending, Some(Ending::PowerCut { .. })));
    assert!(!listed(&off.run.items));
    let prefix = hydo_control::schedule::carry::PREFIX;
    assert!(!off
        .run
        .fin
        .transcript
        .report_lines()
        .iter()
        .any(|l| l.starts_with(prefix)));
    assert!(off.inputs.as_ref().unwrap().files.is_empty());
    let rc = off.recovery.as_ref().unwrap();
    assert!(!writes(&rc.items)
        .iter()
        .any(|(p, _, _)| p.starts_with("/tmp/hydo/api") || p.starts_with("/tmp/hydo/st")));

    // with names: a file, a folder, and a name the first boot never wrote
    let mut p = plan();
    p.carry = vec!["api.session".into(), "st".into(), "never".into()];
    let b = support::boot(&p, "carry").unwrap();
    let on = support::run_schedule(&b, &sched).unwrap();
    assert!(listed(&on.run.items));
    let files = on.inputs.as_ref().unwrap().files.clone();
    let names: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(names[0], "api.session");
    assert!(names[1..].iter().all(|n| n.starts_with("st/")), "{names:?}");
    assert!(names.contains(&"st/bin"));
    assert!(files[0].1.starts_with("tok-") && files[0].1.ends_with(" 7 e\n"));
    let line = hydo_control::schedule::carry::line(&files);
    let t = &on.run.fin.transcript;
    assert!(t.report_lines().contains(&line.as_str()), "no {line}");
    // the transcript hands the same files over (a replay, or a run typed again from it)
    let back = hydo_control::Transcript::parse(&t.to_jsonl()).unwrap();
    assert_eq!(
        hydo_control::RecoveryInputs::from_transcript(&back)
            .unwrap()
            .files,
        files
    );
    assert_eq!(on.replay.report_lines(), t.report_lines());
    // the recovery boot writes each file back, before it starts a service
    let rc = on.recovery.as_ref().unwrap();
    let w = writes(&rc.items);
    for (p, text) in &files {
        let path = format!("/tmp/hydo/{p}");
        let got: String = w
            .iter()
            .filter(|(x, _, _)| *x == path)
            .map(|(_, d, _)| d.as_str())
            .collect();
        assert_eq!(&got, text, "{path}");
        let first = w.iter().find(|(x, _, _)| *x == path).unwrap();
        assert!(!first.2, "{path}: the first write replaces the file");
    }
    let first_write = rc
        .items
        .iter()
        .position(|i| matches!(i, Item::Send { cmd: Command::Write(w), .. } if w.path == "/tmp/hydo/api.session"))
        .unwrap();
    let first_service = rc
        .items
        .iter()
        .position(|i| matches!(i, Item::Send { cmd: Command::Spawn(s), .. } if s.h == "redis"))
        .unwrap();
    assert!(first_write < first_service);
}

#[test]
fn a_cut_at_a_disk_flush_carries_them_too() {
    let mut p = plan();
    p.carry = vec!["api.session".into()];
    let b = support::boot(&p, "carry-cf").unwrap();
    let sched = Schedule::parse("disk=cut dseed=1 cf=3 | run").unwrap();
    let (run, inputs, recovery) = support::run_cut_at_go(&b, &sched).unwrap();
    assert!(matches!(run.fin.ending, Some(Ending::PowerCut { .. })));
    let files = inputs.expect("the cut hands inputs over").files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, "api.session");
    let w = writes(&recovery.expect("a recovery boot").items);
    assert!(w
        .iter()
        .any(|(p, d, _)| p == "/tmp/hydo/api.session" && *d == files[0].1));
}
