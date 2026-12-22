//! A restart while a service it needs is down, cut off, or paused by a timer (Milestone 518,
//! tentative number), on the scripted agent and engine. Milestone 513 made the readiness check
//! of a restart wait while a service it needs is paused (`tests/restart_pause.rs`).
//!
//! The plan has a cache and an app whose readiness check passes only while the cache runs and is
//! not paused (`HYDO_FAKE_DEPS=cache` in the scripted guest). Each schedule restarts the app while
//! the cache is inside a fault window that hydo imposed: killed until its own restart or until the
//! heal, or cut off by a network fault that drops packets. The app's check waits until the
//! window ends, and a check that fails after it is still a failed restart.

use crate::support;

use hydo_agent_proto::msg::{Command, Sig};
use hydo_control::{Ending, Plan};
use hydo_schedule::Schedule;
use support::{Conv, Item};

/// The plan: the cache, and the app that needs it (`depends_on: [cache]`), with the readiness
/// check `ready` and the extra lines `app` (a setup, ...). Both have their own file system, for
/// `L=`, and the cache a port, for `N=`.
fn plan(ready: &str, app: &str) -> Plan {
    let text = format!(
        "name: window-test\ndata:\n  dirs: [cache, app]\nservices:\n\
         \x20 - name: cache\n    cmd: cache-server\n    ready: cache-ping HYDO_FAKE_DEPS=cache\n    port: 6379\n    storage: {{dir: cache, size_mib: 64}}\n\
         \x20 - name: app\n    cmd: app-server\n    ready: {ready}\n    depends_on: [cache]\n    storage: {{dir: app, size_mib: 64}}\n{app}\
         workload:\n  steps: 4\n  run: client\ninvariants:\n  - id: all.done\n    final: true\n    cmd: final-check\n\
         faults: [kill, pause, network, powerloss]\n"
    );
    let m = hydo_manifest::from_embedded(&text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    let mut p = Plan::from_manifest(&m).unwrap();
    p.layout.tc = "/nix/store/...-iproute2/bin/tc".into();
    p
}

fn app_plan() -> Plan {
    plan("app-check HYDO_FAKE_DEPS=cache", "")
}

/// The run of `sched`, twice the same and the same when typed again.
fn run(p: &Plan, sched: &str) -> Conv {
    let b = support::boot(p, "window-test").unwrap();
    let s = Schedule::parse(sched).unwrap();
    let a = support::run_schedule(&b, &s).unwrap();
    let again = support::run_schedule(&b, &s).unwrap();
    assert_eq!(
        a.run.fin.transcript, again.run.fin.transcript,
        "{sched}: two runs differ"
    );
    let mut reference = a.run.fin.transcript.clone();
    reference.header.controller = "replay".into();
    assert_eq!(
        a.replay.to_jsonl(),
        reference.to_jsonl(),
        "{sched}: the transcript typed again differs"
    );
    a.run
}

fn verdict(c: &Conv) -> String {
    match &c.fin.ending {
        Some(Ending::Verdict(v)) => v.clone(),
        e => panic!("not a verdict: {e:?}"),
    }
}

/// The notes, the app's spawns and probes, and the SIGCONTs, in their order.
fn events(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Note { line, .. } => Some(line.clone()),
            Item::Send {
                cmd: Command::Spawn(s),
                ..
            } if s.h == "app" => Some("spawn app".into()),
            Item::Send {
                cmd: Command::Probe(p),
                ..
            } => p.alive.as_ref().map(|h| format!("probe {h}")),
            Item::Send {
                cmd: Command::Signal(s),
                ..
            } if s.sig == Sig::Cont => Some(format!("SIGCONT {}", s.h)),
            _ => None,
        })
        .collect()
}

fn pos(ev: &[String], what: &str) -> usize {
    ev.iter()
        .position(|e| e.contains(what))
        .unwrap_or_else(|| panic!("no {what:?} in {ev:#?}"))
}

/// The app's probes from `from` on, before `to`.
fn probes(ev: &[String], from: usize, to: usize) -> usize {
    ev[from..to].iter().filter(|e| *e == "probe app").count()
}

/// No ERROR: the restart did not fail (the scripted guest's own check may still fail, as it
/// does in other schedules of this plan).
fn ok(c: &Conv) {
    assert!(
        !verdict(c).contains("ERROR"),
        "{}\n{:#?}",
        verdict(c),
        events(&c.items)
    );
}

#[test]
fn a_restart_waits_while_the_service_it_needs_is_down_until_its_own_restart() {
    // the cache is killed before step 1 and restarted before step 3; the app loses its power
    // before step 1 and starts again before step 2, while the cache is down
    let c = run(&app_plan(), "disk=none | run K=cache@1+2 L=app@1+1");
    ok(&c);
    let ev = events(&c.items);
    let start = pos(
        &ev,
        "restarting app before step 2; its readiness check waits until cache runs again",
    );
    let back = pos(&ev, "restarting cache before step 3");
    let check = pos(&ev, "app: the readiness check of its restart before step 3");
    assert!(start < back && back < check, "{ev:#?}");
    assert_eq!(probes(&ev, start, back), 0, "{ev:#?}");
}

#[test]
fn a_restart_waits_for_a_service_killed_until_the_heal() {
    // the kill timer kills the cache during step 1, and only the heal starts it again
    let c = run(&app_plan(), "disk=none | run X=cache@1~1 K=app@2+1");
    ok(&c);
    let ev = events(&c.items);
    let start = pos(
        &ev,
        "restarting app before step 3; its readiness check waits until cache runs again",
    );
    let heal = pos(&ev, "cache is down; restarting it");
    let check = pos(
        &ev,
        "app: the readiness check of its restart after the heal's restarts",
    );
    assert!(start < heal && heal < check, "{ev:#?}");
    assert_eq!(probes(&ev, start, heal), 0, "{ev:#?}");
}

#[test]
fn a_check_that_fails_after_the_heal_is_a_failed_restart() {
    // only the app's first process gets ready: the restart fails also with the cache back
    let p = plan("app-check HYDO_FAKE_DEPS=cache HYDO_FAKE_ONCE", "");
    let c = run(&p, "disk=none | run X=cache@1~1 K=app@2+1");
    let ev = events(&c.items);
    assert!(
        pos(&ev, "cache is down; restarting it")
            < pos(
                &ev,
                "app: the readiness check of its restart after the heal's restarts"
            ),
        "{ev:#?}"
    );
    assert_eq!(
        verdict(&c),
        "HYDO-ORACLE: ERROR app restart failed",
        "{ev:#?}"
    );
}

#[test]
fn a_service_that_the_same_kill_restarts_later_is_waited_for() {
    // K= on both: the app comes first in the target, the cache after it
    let c = run(&app_plan(), "disk=none | run K=app,cache@1+1");
    ok(&c);
    let ev = events(&c.items);
    let start = pos(
        &ev,
        "restarting app before step 2; its readiness check waits until cache runs again",
    );
    let back = pos(&ev, "restarting cache before step 2");
    let check = pos(&ev, "app: the readiness check of its restart before step 2");
    assert!(start < back && back < check, "{ev:#?}");
}

#[test]
fn a_restart_waits_while_a_network_fault_cuts_it_off() {
    // half the packets to the cache's port are lost from step 1 to step 3
    let c = run(
        &app_plan(),
        "disk=none | run K=app@1+1 N=cache@1-3:loss,50%",
    );
    ok(&c);
    let ev = events(&c.items);
    let start = pos(
        &ev,
        "restarting app before step 2; its readiness check waits until the network between app \
         and cache is whole again",
    );
    let heal = pos(&ev, "network healed before step 3");
    let check = pos(&ev, "app: the readiness check of its restart before step 3");
    assert!(start < heal && heal < check, "{ev:#?}");
    assert_eq!(probes(&ev, start, heal), 0, "{ev:#?}");
}

#[test]
fn a_network_fault_of_delays_only_does_not_hold_a_restart() {
    let c = run(
        &app_plan(),
        "disk=none | run K=app@1+1 N=cache@1-3:delay,50ms",
    );
    ok(&c);
    let ev = events(&c.items);
    assert!(!ev.iter().any(|e| e.contains("waits until")), "{ev:#?}");
    let start = pos(&ev, "restarting app before step 2");
    let probe = start + ev[start..].iter().position(|e| e == "probe app").unwrap();
    assert!(probe < pos(&ev, "network healed before step 3"), "{ev:#?}");
}

#[test]
fn a_service_with_a_setup_command_starts_whole_after_the_window() {
    let p = plan("app-check HYDO_FAKE_DEPS=cache", "    setup: app-migrate\n");
    let c = run(&p, "disk=none | run K=app@1+1 P=cache@1+2");
    ok(&c);
    let ev = events(&c.items);
    let wait = pos(
        &ev,
        "the restart of app before step 2 waits until cache is no longer paused (services it \
         needs); its setup, its process and its readiness check start then",
    );
    let resumed = pos(&ev, "RESUMED cache before step 3");
    let start = pos(
        &ev,
        "restarting app before step 3, after the pause of cache",
    );
    assert!(wait < resumed && resumed < start, "{ev:#?}");
    assert!(
        ev[wait..resumed].iter().all(|e| e != "spawn app"),
        "{ev:#?}"
    );
    assert!(ev[start..].iter().any(|e| e == "spawn app"), "{ev:#?}");
}

#[test]
fn a_timed_pause_that_lasts_into_the_restart_is_waited_for() {
    // the timer pauses the cache 1 ms into step 1 for 30 s of guest time
    let c = run(&app_plan(), "disk=none | run K=app@1+1 P=cache@1~1:30000");
    ok(&c);
    let ev = events(&c.items);
    let start = pos(&ev, "restarting app before step 2");
    if ev[start].contains("waits until cache is no longer paused") {
        let resumed = pos(&ev, "RESUMED cache (timer)");
        let probe = resumed + ev[resumed..].iter().position(|e| e == "probe app").unwrap();
        assert!(pos(&ev, "(a timed fault)") < resumed, "{ev:#?}");
        assert!(probe < pos(&ev, "workload steps 2.."), "{ev:#?}");
        assert_eq!(probes(&ev, start, resumed), 0, "{ev:#?}");
    } else {
        // the pause ended before the restart's step
        assert!(pos(&ev, "RESUMED cache (timer)") < start, "{ev:#?}");
    }
}
