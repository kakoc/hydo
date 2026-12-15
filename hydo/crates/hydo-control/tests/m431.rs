//! Milestone 431: `guest.ready_as_user`, which exports `HYDO_PROBE=<service>` in each readiness
//! check, so an image service's `hydo-oci` helper runs the check's commands as the service's
//! user. Without the key the commands are the ones before, so no recorded transcript moves.

use crate::support::{self, Item};
use hydo_agent_proto::msg::Command;
use hydo_control::Plan;

fn plan_of(extra: &str) -> Plan {
    let text = format!(
        "name: m431-test
{extra}services:
  - name: n1
    cmd: node 1
    ready: ping 1
workload:
  steps: 2
  run: client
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

/// The command lines of the boot's readiness checks.
fn probes(p: &Plan) -> Vec<String> {
    let b = support::boot(p, "m431").unwrap();
    b.boot
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Send {
                cmd: Command::Probe(pr),
                ..
            } => Some(pr.argv.join(" ")),
            _ => None,
        })
        .collect()
}

#[test]
fn a_readiness_check_is_marked_only_with_ready_as_user() {
    for (key, want) in [(Some(true), true), (None, false), (Some(false), false)] {
        let extra = match key {
            Some(b) => format!("guest:\n  ready_as_user: {b}\n"),
            None => String::new(),
        };
        let p = plan_of(&extra);
        assert_eq!(p.ready_as_user, key);
        let got = probes(&p);
        assert_eq!(got.len(), 1, "{got:?}");
        let marked = got[0].ends_with("/etc/hydo/prelude.sh; export HYDO_PROBE=n1; ping 1");
        let plain = got[0].ends_with("/etc/hydo/prelude.sh; ping 1");
        assert_eq!((marked, plain), (want, !want), "key {key:?}: {got:?}");
    }
}
