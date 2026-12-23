//! A restart's readiness check under faults that slow a path or could explain a failure
//! (Milestone 529, tentative number), on the scripted agent and engine:
//!
//! - a delay fault on a path that the restarted service needs gives its check more time, and a
//!   check that still fails says in the verdict which delay was in force (`HYDO_FAKE_SLOW=<s>`
//!   in the scripted guest: while a netem qdisc delays packets, the check passes only in a probe
//!   of `s` seconds or more);
//! - a check that runs while a fault window could explain its failure is short at first and is
//!   judged once the window ends, instead of after its whole `ready_timeout`;
//! - a restart that a service's own restart policy makes while a service it needs is paused
//!   holds its readiness check until the pause ends, as a restart of the schedule does.

use crate::support;

use hydo_agent_proto::msg::{Command, Sig};
use hydo_control::{Ending, Plan};
use hydo_schedule::Schedule;
use support::{Conv, Item};

fn plan_of(services: &str) -> Plan {
    let text = format!(
        "name: slow-test\ndata:\n  dirs: [cache, app]\nservices:\n{services}\
         workload:\n  steps: 4\n  run: client\ninvariants:\n  - id: all.done\n    final: true\n    cmd: final-check\n\
         faults: [kill, pause, network]\n"
    );
    let m = hydo_manifest::from_embedded(&text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    let mut p = Plan::from_manifest(&m).unwrap();
    p.layout.tc = "/nix/store/...-iproute2/bin/tc".into();
    p
}

/// The cache, another service that the app does not need, and the app that needs the cache,
/// with the app's readiness check `ready` and the extra lines `extra` of the app.
fn app_plan(ready: &str, extra: &str) -> Plan {
    plan_of(&format!(
        "  - name: cache\n    cmd: cache-server\n    port: 6379\n    ready: cache-ping HYDO_FAKE_DEPS=cache\n\
         \x20 - name: other\n    cmd: other-server\n    port: 7000\n    ready: other-ping HYDO_FAKE_DEPS=other\n\
         \x20 - name: app\n    cmd: app-server\n    ready: {ready}\n    port: 8080\n    depends_on: [cache]\n{extra}"
    ))
}

/// The run of `sched`, twice the same and the same when typed again.
fn run(p: &Plan, sched: &str) -> Conv {
    let b = support::boot(p, "slow-test").unwrap();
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

/// The notes, the spawns and the probes of the app (with their limits), and the SIGCONTs, in
/// their order.
fn events(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Note { line, .. } => Some(line.clone()),
            Item::Send {
                cmd: Command::Spawn(s),
                by,
                ..
            } => Some(format!("spawn {} by {by}", s.h)),
            Item::Send {
                cmd: Command::Probe(p),
                ..
            } => p
                .alive
                .as_ref()
                .map(|h| format!("probe {h} {}ms", p.deadline_ms)),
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
fn a_check_under_a_delay_on_a_path_it_needs_gets_more_time() {
    // the start needs 150 s while the cache's packets are delayed by 1 s: more than its 120 s,
    // less than the 500 round trips of 1 s that hydo adds
    let p = app_plan("app-check HYDO_FAKE_SLOW=150", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=cache@1-3:delay,1000ms");
    ok(&c);
    let ev = events(&c.items);
    let first = pos(&ev, "probe app 120000ms");
    let more = pos(
        &ev,
        "app: not ready while the network between app and cache was delayed by 1000 ms; its \
         readiness check goes on for 500s more (a delay fault: 500 round trips of 1000 ms, at \
         most 600s)",
    );
    let second = pos(&ev, "probe app 500000ms");
    let ready = pos(&ev, "app ready after");
    assert!(first < more && more < second && second < ready, "{ev:#?}");
    // the same process: no new spawn of the app after the first check
    assert!(
        ev[first..].iter().all(|e| !e.starts_with("spawn app")),
        "{ev:#?}"
    );
}

#[test]
fn a_check_that_still_fails_under_a_delay_says_so_in_the_verdict() {
    let p = app_plan("app-check HYDO_FAKE_SLOW=100000", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=cache@1-3:delay,1000ms");
    let ev = events(&c.items);
    pos(&ev, "app NOT ready after 500s more");
    assert_eq!(
        verdict(&c),
        "HYDO-ORACLE: ERROR app restart failed (while the network between app and cache was \
         delayed by 1000 ms)",
        "{ev:#?}"
    );
    // a larger delay adds at most 600 s
    let c = run(&p, "disk=none | run K=app@1+1 N=cache@1-3:delay,5000ms");
    let ev = events(&c.items);
    pos(&ev, "probe app 600000ms");
    assert!(verdict(&c).ends_with("was delayed by 5000 ms)"), "{ev:#?}");
}

#[test]
fn a_delay_on_a_path_it_does_not_need_changes_nothing() {
    // the app needs the cache, not the other service: its check gets no more time, and the
    // verdict is the one it was
    let p = app_plan("app-check HYDO_FAKE_SLOW=150", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=other@1-3:delay,1000ms");
    let ev = events(&c.items);
    assert!(!ev.iter().any(|e| e.contains("goes on for")), "{ev:#?}");
    assert_eq!(
        verdict(&c),
        "HYDO-ORACLE: ERROR app restart failed",
        "{ev:#?}"
    );
}

#[test]
fn a_delay_on_its_own_port_gives_its_check_more_time() {
    let p = app_plan("app-check HYDO_FAKE_SLOW=150", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=app@1-3:delay,1000ms");
    ok(&c);
    pos(
        &events(&c.items),
        "app: not ready while the network to app was delayed by 1000 ms",
    );
}

#[test]
fn a_check_that_a_window_could_explain_is_short_at_first() {
    // half the packets to the app's own port are lost from step 1 to step 3: its first check
    // gets 10 s, not its 120 s, and the same process is judged after the heal
    let p = app_plan("app-check HYDO_FAKE_NET", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=app@1-3:loss,50%");
    ok(&c);
    let ev = events(&c.items);
    let first = pos(&ev, "probe app 10000ms");
    let short = pos(
        &ev,
        "app NOT ready after 10s, while a fault of the schedule could explain it",
    );
    let held = pos(
        &ev,
        "it is not judged until the network to app is whole again",
    );
    let heal = pos(&ev, "network healed before step 3");
    let again = pos(&ev, "probe app 120000ms");
    assert!(
        first < short && short < held && held < heal && heal < again,
        "{ev:#?}"
    );
    // a check that passes at once under the window takes the path it took before
    let p = app_plan("app-check", "");
    let c = run(&p, "disk=none | run K=app@1+1 N=app@1-3:loss,50%");
    let ev = events(&c.items);
    assert!(!ev.iter().any(|e| e.contains("not judged")), "{ev:#?}");
}

#[test]
fn a_restart_policy_holds_its_check_while_a_service_it_needs_is_paused() {
    // the app's first process ends by itself while the cache is paused; its policy starts it
    // again at once, and its check waits until the cache runs on
    let p = app_plan("app-check HYDO_FAKE_DEPS=cache", "    restart: always\n");
    let p = {
        let mut p = p;
        let app = p.services.iter_mut().find(|s| s.name == "app").unwrap();
        app.cmd = "app-server HYDO_FAKE_EXIT=1/wl+20/1".into();
        p
    };
    let c = run(&p, "disk=none | run P=cache@0+3");
    ok(&c);
    let ev = events(&c.items);
    let start = pos(
        &ev,
        "restarting app (restart: always); its readiness check waits until cache is no longer \
         paused (services it needs)",
    );
    let spawn = pos(&ev, "spawn app by restart:app");
    let resumed = pos(&ev, "RESUMED cache before step 3");
    let check = pos(
        &ev,
        "app: the readiness check of its restart (restart: always), after the faults it waited for",
    );
    let ready = pos(&ev, "app ready after");
    assert!(
        start < spawn && spawn < resumed && resumed < check && check < ready,
        "{ev:#?}"
    );
    assert!(!ev.iter().any(|e| e.contains("did not come up")), "{ev:#?}");
}
