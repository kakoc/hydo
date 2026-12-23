//! Milestone 521: a power cut carries the lines of `$HYDO_ACKED` into the recovery boot as the
//! workload wrote them, on the scripted agent and engine.
//!
//! A workload that writes a line of several words for each acknowledged write (`post 1 0`) got,
//! before, one word per line in the recovery boot's `$HYDO_ACKED` (`post`, `1`, `0`), so a check
//! that reads whole lines found no acknowledged write after every power cut (campaign T, an app
//! whose client writes such lines). Now each line is one id, for a `C=` cut, for the cut that the
//! engine makes at the workload's end (`cf=`), and in the inputs that a run's transcript hands
//! over. A workload that writes one word per line gets what it got before: the same ids, the same
//! report lines, and no `hydo-explore-acked-lines:` line.

use crate::support;

use hydo_agent_proto::msg::Command;
use hydo_control::schedule::{id_lines, ACKED_LINES_PREFIX};
use hydo_control::{Ending, Plan};
use hydo_schedule::Schedule;
use support::Item;

fn plan(words: bool) -> Plan {
    let run = if words {
        "client HYDO_FAKE_ACKED_WORDS"
    } else {
        "client"
    };
    let text = format!(
        "name: ackedlines
services:
  - name: db
    cmd: db-server
    ready: db-ping
workload:
  steps: 8
  run: {run}
invariants:
  - id: all.done
    final: true
    cmd: final-check
"
    );
    let m = hydo_manifest::from_embedded(&text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    Plan::from_manifest(&m).unwrap()
}

fn boot(p: &Plan, salt: &str) -> support::Booted {
    (0..20)
        .find_map(|i| support::boot(p, &format!("{salt}#{i}")).ok())
        .expect("a boot reached S1")
}

fn reports<'a>(items: &'a [Item], prefix: &str) -> Vec<&'a str> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Report { line, .. } => line.strip_prefix(prefix),
            _ => None,
        })
        .collect()
}

/// What the recovery boot's controller wrote into its `$HYDO_ACKED`.
fn recovery_acked(items: &[Item]) -> String {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Send {
                cmd: Command::Write(w),
                ..
            } if w.path == "/tmp/hydo/acked" => Some(w.data.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn id_lines_keep_a_line_of_words_and_give_the_words_of_a_word_per_line_file() {
    assert_eq!(id_lines("post 1 0\npost 2 0\n"), ["post 1 0", "post 2 0"]);
    assert_eq!(id_lines("  a b  \r\n\n\tc\n"), ["a b", "c"]);
    for t in [
        "1\n2\n3\n",
        "1\n2\n3",
        "\n 1 \n\n2\t\n3\n",
        "w:0,e,a,b,c,d\nEND\n",
    ] {
        let words: Vec<String> = t.split_whitespace().map(str::to_string).collect();
        assert_eq!(id_lines(t), words, "{t:?}");
    }
}

#[test]
fn a_cut_carries_lines_of_several_words_as_written() {
    let p = plan(true);
    let b = boot(&p, "ackedlines");
    let s = Schedule::parse("disk=cut dseed=1 | run C=6").unwrap();
    let r = support::run_schedule(&b, &s).unwrap();
    let Some(Ending::PowerCut { acked, .. }) = &r.run.fin.ending else {
        panic!("a power cut: {:?}", r.run.fin.ending)
    };
    assert!(!acked.is_empty(), "the workload acknowledged something");
    for a in acked {
        let w: Vec<&str> = a.split(' ').collect();
        assert!(
            w.len() == 3 && w[0] == "post" && w[2] == "0",
            "{a:?} in {acked:?}"
        );
    }
    // the words line is as before, and the lines line has the lines
    let words = reports(&r.run.items, "hydo-explore-acked:");
    assert_eq!(words.len(), 1);
    assert_eq!(
        words[0].split_whitespace().count(),
        3 * acked.len(),
        "{}",
        words[0]
    );
    let lines = reports(&r.run.items, ACKED_LINES_PREFIX);
    assert_eq!(lines.len(), 1);
    let got: Vec<String> = serde_json::from_str(lines[0].trim()).unwrap();
    assert_eq!(&got, acked);
    // the recovery boot's $HYDO_ACKED has one line per acknowledged write
    let rec = r.recovery.expect("a recovery boot");
    let text = recovery_acked(&rec.items);
    let want: String = acked.iter().map(|a| format!("{a}\n")).collect();
    assert_eq!(text, want);
}

#[test]
fn a_cut_by_the_engine_at_the_workloads_end_carries_the_lines_too() {
    let p = plan(true);
    let b = boot(&p, "ackedlines-cf");
    let s = Schedule::parse("disk=cut dseed=1 cf=3 | run").unwrap();
    let (run, inputs, recovery) = support::run_cut_at_go(&b, &s).unwrap();
    let Some(Ending::PowerCut { acked, .. }) = &run.fin.ending else {
        panic!("a power cut: {:?}", run.fin.ending)
    };
    assert!(!acked.is_empty());
    assert!(acked.iter().all(|a| a.starts_with("post ")), "{acked:?}");
    let inputs = inputs.expect("the transcript hands inputs over");
    assert_eq!(&inputs.acked, acked);
    let text = recovery_acked(&recovery.expect("a recovery boot").items);
    let want: String = acked.iter().map(|a| format!("{a}\n")).collect();
    assert_eq!(text, want);
}

#[test]
fn a_word_per_line_workload_gets_what_it_got_before() {
    let p = plan(false);
    let b = boot(&p, "ackedlines-words");
    for s in ["disk=cut dseed=1 | run C=6", "disk=none dseed=1 | run"] {
        let r = support::run_schedule(&b, &Schedule::parse(s).unwrap()).unwrap();
        assert!(reports(&r.run.items, ACKED_LINES_PREFIX).is_empty(), "{s}");
        if let Some(Ending::PowerCut { acked, .. }) = &r.run.fin.ending {
            // the ids are the words of the report line, as the engine read them before
            let (_, words, _) = support::oracle_of(&r.run.items);
            assert_eq!(acked, &words, "{s}");
        }
    }
    let s = Schedule::parse("disk=cut dseed=1 cf=3 | run").unwrap();
    let (run, inputs, _) = support::run_cut_at_go(&b, &s).unwrap();
    assert!(reports(&run.items, ACKED_LINES_PREFIX).is_empty());
    let (_, words, _) = support::oracle_of(&run.items);
    assert_eq!(inputs.expect("inputs").acked, words);
}
