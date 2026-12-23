//! What Milestones 513 and 518 (tentative numbers) left of a restart while hydo keeps something
//! it needs unavailable (Milestone 526, tentative number), on the scripted agent and engine:
//!
//! - a network fault on the restarted service's own port, through which its readiness check
//!   asks it (`HYDO_FAKE_NET` in the scripted guest: the check passes only while no netem qdisc
//!   drops packets);
//! - a manifest without `depends_on:`, where a restart waits only for the services before it that
//!   its commands name, and a check that fails while any other service is in a fault window is
//!   not judged until the window ends;
//! - a service it needs that stays down after the heal (`restart_may_fail`), and a power cut
//!   while it waits: a note says that the restart was not judged.

use crate::support;

use hydo_agent_proto::msg::{Command, Sig};
use hydo_control::{Ending, Plan};
use hydo_schedule::Schedule;
use support::{Conv, Item};

fn plan_of(services: &str, extra: &str) -> Plan {
    let text = format!(
        "name: edges-test\ndata:\n  dirs: [cache, app]\nservices:\n{services}\
         workload:\n  steps: 4\n  run: client\ninvariants:\n  - id: all.done\n    final: true\n    cmd: final-check\n\
         faults: [kill, pause, network, powerloss]\n{extra}"
    );
    let m = hydo_manifest::from_embedded(&text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    let mut p = Plan::from_manifest(&m).unwrap();
    p.layout.tc = "/nix/store/...-iproute2/bin/tc".into();
    p
}

/// The cache, and the app that needs it, with the app's readiness check `ready`, its port, and
/// the readiness check and extra lines `cache` of the cache.
fn app_plan(ready: &str, cache: &str) -> Plan {
    let cache = if cache.is_empty() {
        "    ready: cache-ping HYDO_FAKE_DEPS=cache\n"
    } else {
        cache
    };
    plan_of(
        &format!(
            "  - name: cache\n    cmd: cache-server\n    port: 6379\n{cache}\
             \x20 - name: app\n    cmd: app-server\n    ready: {ready}\n    port: 8080\n    depends_on: [cache]\n    storage: {{dir: app, size_mib: 64}}\n"
        ),
        "",
    )
}

/// A manifest without `depends_on:`: a database and a cache, then the app, whose command names
/// the database only, with the readiness check `ready`.
fn keyless_plan(ready: &str) -> Plan {
    plan_of(
        &format!(
            "  - name: db\n    cmd: db-server\n    ready: db-ping HYDO_FAKE_DEPS=db\n    port: 5432\n\
             \x20 - name: cache\n    cmd: cache-server\n    ready: cache-ping HYDO_FAKE_DEPS=cache\n    port: 6379\n\
             \x20 - name: app\n    cmd: app-server --db postgres://u@db:5432/app\n    ready: {ready}\n"
        ),
        "",
    )
}

/// The run of `sched`, twice the same and the same when typed again.
fn ran(p: &Plan, sched: &str) -> support::Ran {
    let b = support::boot(p, "edges-test").unwrap();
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
    a
}

fn run(p: &Plan, sched: &str) -> Conv {
    ran(p, sched).run
}

fn verdict(c: &Conv) -> String {
    match &c.fin.ending {
        Some(Ending::Verdict(v)) => v.clone(),
        e => panic!("not a verdict: {e:?}"),
    }
}

/// The notes, the spawns and probes of the app, and the SIGCONTs, in their order.
fn events(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Note { line, .. } => Some(line.clone()),
            Item::Send {
                cmd: Command::Spawn(s),
                ..
            } => Some(format!("spawn {}", s.h)),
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

fn ok(c: &Conv) {
    assert!(
        !verdict(c).contains("ERROR"),
        "{}\n{:#?}",
        verdict(c),
        events(&c.items)
    );
}

#[test]
fn a_check_that_fails_through_a_fault_on_its_own_port_is_judged_after_the_heal() {
    // half the packets to the app's own port are lost from step 1 to step 3, and the app's
    // check asks that port
    let p = app_plan("app-check HYDO_FAKE_NET", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=app@1-3:loss,50%");
    ok(&c);
    let ev = events(&c.items);
    let first = pos(&ev, "restarting app before step 2");
    let held = pos(
        &ev,
        "app: the readiness check of its restart before step 2 failed while the network to app \
         was cut off; it is not judged until the network to app is whole again",
    );
    let heal = pos(&ev, "network healed before step 3");
    let check = pos(&ev, "app: the readiness check of its restart before step 3");
    assert!(first < held && held < heal && heal < check, "{ev:#?}");
    // the same process is checked again: no new spawn of the app
    assert!(ev[held..].iter().all(|e| e != "spawn app"), "{ev:#?}");
}

#[test]
fn a_check_that_still_fails_after_the_heal_is_a_failed_restart() {
    let p = app_plan("app-check HYDO_FAKE_NET HYDO_FAKE_ONCE", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=app@1-3:loss,50%");
    let ev = events(&c.items);
    assert!(
        pos(
            &ev,
            "it is not judged until the network to app is whole again"
        ) < pos(&ev, "network healed before step 3"),
        "{ev:#?}"
    );
    assert_eq!(
        verdict(&c),
        "HYDO-ORACLE: ERROR app restart failed",
        "{ev:#?}"
    );
}

#[test]
fn a_fault_of_delays_on_its_own_port_changes_nothing() {
    let p = app_plan("app-check HYDO_FAKE_NET", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=app@1-3:delay,50ms");
    ok(&c);
    let ev = events(&c.items);
    assert!(!ev.iter().any(|e| e.contains("not judged")), "{ev:#?}");
}

#[test]
fn without_depends_on_a_restart_waits_only_for_the_services_it_names() {
    // the app's command names the database, not the cache: a pause of the cache does not hold
    // its check, as a pause of the database does
    let p = keyless_plan("app-check HYDO_FAKE_DEPS=db");
    let c = run(&p, "disk=none | run K=app@1+1 P=cache@1+2");
    ok(&c);
    let ev = events(&c.items);
    assert!(!ev.iter().any(|e| e.contains("waits until")), "{ev:#?}");
    let start = pos(&ev, "restarting app before step 2");
    let probe = start + ev[start..].iter().position(|e| e == "probe app").unwrap();
    assert!(probe < pos(&ev, "RESUMED cache before step 3"), "{ev:#?}");
    let c = run(&p, "disk=none | run K=app@1+1 P=db@1+2");
    ok(&c);
    let ev = events(&c.items);
    pos(
        &ev,
        "restarting app before step 2; its readiness check waits until db is no longer paused",
    );
}

#[test]
fn without_depends_on_a_service_it_uses_without_naming_it_is_still_covered() {
    // the app also needs the cache, which nothing in the manifest says: its check fails while
    // the cache is paused, and that failure is judged only after the pause
    let p = keyless_plan("app-check HYDO_FAKE_DEPS=db,cache");
    let c = run(&p, "disk=none | run K=app@1+1 P=cache@1+2");
    ok(&c);
    let ev = events(&c.items);
    let held = pos(
        &ev,
        "app: the readiness check of its restart before step 2 failed while cache was paused; it \
         is not judged until cache is no longer paused",
    );
    let resumed = pos(&ev, "RESUMED cache before step 3");
    let check = pos(&ev, "app: the readiness check of its restart before step 3");
    assert!(held < resumed && resumed < check, "{ev:#?}");
}

#[test]
fn without_depends_on_a_peer_after_it_that_the_same_kill_restarts_is_covered() {
    // two nodes whose checks need each other: n1 comes back first and cannot be ready until n2
    // runs again, which the same K= starts right after it
    let p = plan_of(
        "  - name: n1\n    cmd: node 1\n    ready: node-check HYDO_FAKE_DEPS=n2\n\
         \x20 - name: n2\n    cmd: node 2\n    ready: node-check HYDO_FAKE_DEPS=n1\n    start_after: started\n",
        "",
    );
    let c = run(&p, "disk=none | run K=n1,n2@1+1");
    ok(&c);
    let ev = events(&c.items);
    let held = pos(
        &ev,
        "n1: the readiness check of its restart before step 2 failed while n2 was unavailable",
    );
    let n2 = pos(&ev, "restarting n2 before step 2");
    let check = pos(
        &ev,
        "n1: the readiness check of its restart before step 2, after",
    );
    assert!(held < n2 && n2 < check, "{ev:#?}");
}

#[test]
fn a_restart_whose_dependency_stays_down_says_that_it_was_not_judged() {
    // the kill timer kills the cache during step 1; its restart at the heal fails, which its
    // restart_may_fail allows, and the app's restart waited for it
    let p = app_plan(
        "app-check HYDO_FAKE_DEPS=cache",
        "    ready: cache-ping HYDO_FAKE_ONCE\n    restart_may_fail: true\n",
    );
    let c = run(&p, "disk=none | run X=cache@1~1 K=app@2+1");
    let ev = events(&c.items);
    let line = pos(
        &ev,
        "app: its restart before step 3 is not judged: cache stayed down after the faults",
    );
    let note = pos(&ev, "HYDO-RESTART-UNJUDGED");
    assert!(line < note, "{ev:#?}");
    let v: serde_json::Value = serde_json::from_str(ev[note].split_once(' ').unwrap().1).unwrap();
    assert_eq!(v["service"], "app");
    assert_eq!(v["at"], 3);
    assert_eq!(v["why"], "down");
    assert_eq!(v["what"], "cache");
    assert_eq!(
        verdict(&c),
        "HYDO-ORACLE: ERROR restart after the faults (cache)",
        "{ev:#?}"
    );
}

#[test]
fn a_power_cut_while_a_restart_waits_says_that_it_was_not_judged() {
    // the cache is down from step 1 to step 4; the app's restart before step 2 waits for it,
    // and the power cut before step 3 ends the boot first
    let p = app_plan("app-check HYDO_FAKE_DEPS=cache", "");
    let r = ran(&p, "disk=none | run K=cache@1+3 L=app@1+1 C=3");
    let c = &r.run;
    assert!(
        matches!(c.fin.ending, Some(Ending::PowerCut { .. })),
        "{:?}",
        c.fin.ending
    );
    let ev = events(&c.items);
    let wait = pos(
        &ev,
        "restarting app before step 2; its readiness check waits until cache runs again",
    );
    let cut = pos(&ev, "POWER CUT before step 3");
    let line = pos(
        &ev,
        "app: its restart before step 2 is not judged: the power cut came while its readiness \
         check waited until cache runs again; the recovery boot starts app again with its \
         readiness check",
    );
    let note = pos(&ev, "HYDO-RESTART-UNJUDGED");
    assert!(wait < cut && cut < line && line < note, "{ev:#?}");
    let v: serde_json::Value = serde_json::from_str(ev[note].split_once(' ').unwrap().1).unwrap();
    assert_eq!(v["why"], "power-cut");
    assert_eq!(v["recovery"], true);
    // the recovery boot starts the app with its readiness check
    if let Some(rec) = &r.recovery {
        let ev = events(&rec.items);
        assert!(ev.iter().any(|e| e == "probe app"), "{ev:#?}");
    }
}
