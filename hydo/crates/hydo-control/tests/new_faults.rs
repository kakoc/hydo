//! Milestone 401 on the scripted agent and engine: a graceful stop before a step (`K=...:term`)
//! and at an event (`A=<event>:term-<svc>`).
//!
//! Checked for every schedule: two runs give the same transcript, and the transcript typed again
//! by the ReplayController gives the same records (`hydo repro --transcript`). Semantically: a
//! graceful stop sends SIGTERM (no SIGKILL to a service that ends by itself) and the service starts
//! again where `K=` restarts it; a schedule without the tokens sends no SIGTERM.

use crate::support;

use hydo_agent_proto::msg::{Command, Sig};
use hydo_control::Plan;
use hydo_schedule::Schedule;
use serde_json::json;
use support::{boot, run_schedule, Item};

fn plan() -> Plan {
    let svc = |n: &str| json!({"name": n, "cmd": format!("serve {n}"), "ready": "true", "port": 1});
    let m = json!({
        "name": "t",
        "services": [svc("n1"), svc("n2"), svc("n3")],
        "groups": [{"name": "nodes", "services": ["n1", "n2", "n3"]}],
        "workload": {"steps": 8, "run": "true"},
        "invariants": [{"id": "x", "cmd": "true"}],
        "faults": ["kill", "pause", "network", "cut", "clock", "term"],
    });
    let mm = hydo_manifest::from_embedded(&serde_json::to_string(&m).unwrap(), None).unwrap();
    Plan::from_manifest(&mm).unwrap()
}

fn signals(items: &[Item], h: &str) -> Vec<Sig> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Send {
                cmd: Command::Signal(s),
                ..
            } if s.h == h => Some(s.sig),
            _ => None,
        })
        .collect()
}

fn notes(items: &[Item]) -> Vec<&str> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Note { line, .. } => Some(line.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn graceful_stops_act_and_replay() {
    let plan = plan();
    let b = (1..20)
        .map(|i| format!("m401-{i}"))
        .find_map(|salt| boot(&plan, &salt).ok())
        .expect("a boot reaches S1");
    for text in [
        "disk=none | run",
        "disk=none | run K=n2@2+3:term",
        "disk=none | run K=n2@2+3",
        "disk=none | run A=server.place_acked:term-n3",
    ] {
        let s: Schedule = text.parse().unwrap();
        let ran = run_schedule(&b, &s).unwrap();
        assert_eq!(
            ran.replay.records, ran.run.fin.transcript.records,
            "{text}: replay"
        );
        let again = run_schedule(&b, &s).unwrap();
        assert_eq!(
            again.run.fin.transcript, ran.run.fin.transcript,
            "{text}: two runs"
        );
        let items = &ran.run.items;
        let ns = notes(items);
        match text {
            "disk=none | run" | "disk=none | run K=n2@2+3" => {
                assert!(!signals(items, "n2").contains(&Sig::Term), "{text}");
                assert!(!ns.iter().any(|l| l.contains("gracefully")), "{text}");
            }
            "disk=none | run K=n2@2+3:term" => {
                assert_eq!(signals(items, "n2")[0], Sig::Term, "{text}");
                assert!(
                    ns.iter()
                        .any(|l| l.contains("STOPPED n2 gracefully before step 2")),
                    "{text}: {ns:#?}"
                );
                assert!(ns.iter().any(|l| l.contains("restarting n2 before step 5")));
            }
            "disk=none | run A=server.place_acked:term-n3" => {
                assert!(ns.iter().any(|l| l.contains("REACT A=")), "{text}: {ns:#?}");
                assert_eq!(signals(items, "n3")[0], Sig::Term, "{text}");
                assert!(ns
                    .iter()
                    .any(|l| l.contains("STOPPED n3 gracefully at the reaction")));
            }
            _ => unreachable!(),
        }
    }
}
