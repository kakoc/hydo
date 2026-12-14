//! Milestone 401 on the scripted agent and engine: a graceful stop before a step (`K=...:term`)
//! and at an event (`A=<event>:term-<svc>`), and a change of a cluster's members (`J=`).
//!
//! Checked for every schedule: two runs give the same transcript, and the transcript typed again
//! by the ReplayController gives the same records (`hydo repro --transcript`). Semantically: a
//! graceful stop sends SIGTERM (no SIGKILL to a service that ends by itself) and the service starts
//! again where `K=` restarts it; `J=` runs the group's `remove:` command before its step with
//! `$HYDO_MEMBER` naming the member, and its `add:` before step at+back; a schedule without the
//! tokens sends neither.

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
        "groups": [{"name": "nodes", "services": ["n1", "n2", "n3"],
                    "remove": "drop-member \"$HYDO_MEMBER\"", "add": "add-member \"$HYDO_MEMBER\""}],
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

/// The `Run` commands whose text names `word`, with their environment.
fn runs_with<'a>(items: &'a [Item], word: &str) -> Vec<(&'a [String], String)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Send {
                cmd: Command::Run(r),
                ..
            } if r.argv.iter().any(|a| a.contains(word)) => Some((
                r.argv.as_slice(),
                r.env.clone().unwrap_or_default().join(" "),
            )),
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
fn graceful_stops_and_removals_act_and_replay() {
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
        "disk=none | run J=n2@3",
        "disk=none | run J=nodes.one.1@3+2",
        "disk=none | run K=n2@2+4 J=n2@3",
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
        let removes = runs_with(items, "drop-member");
        let adds = runs_with(items, "add-member");
        match text {
            "disk=none | run" | "disk=none | run K=n2@2+3" => {
                assert!(removes.is_empty() && adds.is_empty(), "{text}");
                assert!(!signals(items, "n2").contains(&Sig::Term), "{text}");
                assert!(!ns.iter().any(|l| l.contains("gracefully")), "{text}");
            }
            "disk=none | run K=n2@2+3:term" => {
                // Milestone 424: the main process alone is stopped, then gets SIGTERM from the
                // script that finds it (as `docker stop` signals process 1), not the whole tree
                assert_eq!(signals(items, "n2")[0], Sig::Stop, "{text}");
                assert!(!signals(items, "n2").contains(&Sig::Term), "{text}");
                assert_eq!(runs_with(items, "echo several").len(), 1, "{text}");
                assert_eq!(runs_with(items, "kill -KILL $p").len(), 1, "{text}");
                assert!(
                    ns.iter()
                        .any(|l| l.contains("STOPPED n2 gracefully before step 2")),
                    "{text}: {ns:#?}"
                );
                assert!(ns.iter().any(|l| l.contains("restarting n2 before step 5")));
            }
            "disk=none | run A=server.place_acked:term-n3" => {
                assert!(ns.iter().any(|l| l.contains("REACT A=")), "{text}: {ns:#?}");
                assert_eq!(signals(items, "n3")[0], Sig::Stop, "{text}");
                assert!(!signals(items, "n3").contains(&Sig::Term), "{text}");
                assert!(ns
                    .iter()
                    .any(|l| l.contains("STOPPED n3 gracefully at the reaction")));
            }
            "disk=none | run J=n2@3" => {
                assert_eq!(removes.len(), 1, "{text}");
                assert!(removes[0].1.contains("HYDO_MEMBER=n2"), "{:?}", removes[0]);
                assert!(removes[0].1.contains("HYDO_GROUP=nodes"));
                assert!(adds.is_empty());
                assert!(
                    ns.iter().any(|l| l.contains("before step 3 (remove:")
                        || l.contains("remove: of n2 in the group nodes before step 3 failed")),
                    "{text}: {ns:#?}"
                );
            }
            "disk=none | run J=nodes.one.1@3+2" => {
                assert!(
                    ns.iter().any(|l| l.contains("J: nodes.one.1 = n2")),
                    "{ns:#?}"
                );
                assert_eq!((removes.len(), adds.len()), (1, 1), "{text}");
                assert!(adds[0].1.contains("HYDO_MEMBER=n2"));
            }
            "disk=none | run K=n2@2+4 J=n2@3" => {
                // the member is removed while it is down: the kill first, the removal later
                let k = ns
                    .iter()
                    .position(|l| l.contains("KILLED n2 before step 2"));
                let r = ns
                    .iter()
                    .position(|l| l.contains("n2") && l.contains("before step 3"));
                assert!(k.is_some() && r.is_some() && k < r, "{ns:#?}");
                assert_eq!(removes.len(), 1);
            }
            _ => unreachable!(),
        }
    }
}
