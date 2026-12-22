//! A restart while a service it needs is paused (Milestone 513, tentative number), on the
//! scripted agent and engine.
//!
//! The plan has a cache and an app whose readiness check passes only while the cache runs and is
//! not paused (`HYDO_FAKE_DEPS=cache` in the scripted guest), as a server whose health check asks
//! its Redis. `K=app@1+1 P=cache@1+2` kills the app before step 1, pauses the cache until step 3
//! and restarts the app before step 2. The app's process starts before step 2, as before, and its
//! readiness check waits until the cache is resumed. Before, the check ran at once, failed, and
//! the run ended in `ERROR app restart failed` before the step that ends the pause.

use crate::support;

use hydo_agent_proto::msg::{Command, Sig};
use hydo_control::{Ending, Plan};
use hydo_schedule::Schedule;
use support::{Conv, Item};

/// The plan: `first` services before the cache, the cache, and the app with `deps` (None: no
/// `depends_on:` key) and readiness check `ready`.
fn plan(first: &str, deps: Option<&str>, ready: &str) -> Plan {
    let d = deps
        .map(|d| format!("    depends_on: [{d}]\n"))
        .unwrap_or_default();
    let text = format!(
        "name: pause-test\nservices:\n{first}  - name: cache\n    cmd: cache-server\n    ready: cache-ping HYDO_FAKE_DEPS=cache\n\
         \x20 - name: app\n    cmd: app-server\n    ready: {ready}\n{d}\
         workload:\n  steps: 4\n  run: client\ninvariants:\n  - id: all.done\n    final: true\n    cmd: final-check\n"
    );
    let m = hydo_manifest::from_embedded(&text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    Plan::from_manifest(&m).unwrap()
}

fn app_plan(deps: Option<&str>) -> Plan {
    plan("", deps, "app-check HYDO_FAKE_DEPS=cache")
}

/// The run of `sched`, twice the same and the same when typed again.
fn run(p: &Plan, sched: &str) -> Conv {
    let b = support::boot(p, "pause-test").unwrap();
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

/// The notes, the app's spawns and probes, and the cache's SIGCONT, in their order.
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

#[test]
fn the_readiness_check_of_a_restart_waits_for_the_end_of_the_pause() {
    let c = run(
        &app_plan(Some("cache")),
        "disk=none | run K=app@1+1 P=cache@1+2",
    );
    assert!(
        verdict(&c).starts_with("HYDO-ORACLE: OK"),
        "{}",
        verdict(&c)
    );
    let ev = events(&c.items);
    let start = pos(
        &ev,
        "restarting app before step 2; its readiness check waits until cache is no longer paused",
    );
    let resumed = pos(&ev, "RESUMED cache before step 3");
    let check = pos(&ev, "app: the readiness check of its restart before step 3");
    // the process starts before step 2, its check runs after the SIGCONT before step 3
    let spawn = start + ev[start..].iter().position(|e| e == "spawn app").unwrap();
    let probe = check + ev[check..].iter().position(|e| e == "probe app").unwrap();
    assert!(start < spawn && spawn < resumed, "{ev:#?}");
    assert!(
        ev[spawn..resumed].iter().all(|e| e != "probe app"),
        "{ev:#?}"
    );
    assert!(resumed < check && check < probe, "{ev:#?}");
}

#[test]
fn a_pause_that_ends_at_the_restart_step_ends_before_the_check() {
    let c = run(
        &app_plan(Some("cache")),
        "disk=none | run K=app@1+1 P=cache@1+1",
    );
    assert!(
        verdict(&c).starts_with("HYDO-ORACLE: OK"),
        "{}",
        verdict(&c)
    );
    let ev = events(&c.items);
    assert!(
        pos(
            &ev,
            "restarting app before step 2; its readiness check waits"
        ) < pos(&ev, "RESUMED cache before step 2"),
        "{ev:#?}"
    );
    assert!(
        pos(&ev, "RESUMED cache before step 2")
            < pos(&ev, "app: the readiness check of its restart before step 2"),
        "{ev:#?}"
    );
}

#[test]
fn without_depends_on_the_services_before_it_count() {
    let c = run(&app_plan(None), "disk=none | run K=app@1+1 P=cache@1+2");
    assert!(
        verdict(&c).starts_with("HYDO-ORACLE: OK"),
        "{}",
        verdict(&c)
    );
    let ev = events(&c.items);
    pos(&ev, "app: the readiness check of its restart before step 3");
}

#[test]
fn a_pause_that_lasts_to_the_end_ends_before_the_check() {
    let c = run(
        &app_plan(Some("cache")),
        "disk=none | run K=app@1+1 P=cache@1+9",
    );
    assert!(
        verdict(&c).starts_with("HYDO-ORACLE: OK"),
        "{}",
        verdict(&c)
    );
    let ev = events(&c.items);
    assert!(
        pos(&ev, "RESUMED cache at the end")
            < pos(&ev, "app: the readiness check of its restart at the end"),
        "{ev:#?}"
    );
}

#[test]
fn a_service_that_needs_no_paused_service_is_checked_at_once() {
    // `other` comes first and needs nothing: its restart is as before
    let p = plan(
        "  - name: other\n    cmd: other-server\n    ready: other-ping HYDO_FAKE_DEPS=other\n",
        Some("cache"),
        "app-check HYDO_FAKE_DEPS=cache",
    );
    let c = run(&p, "disk=none | run K=other@1+1 P=cache@1+2");
    assert!(!verdict(&c).contains("ERROR"), "{}", verdict(&c));
    let ev = events(&c.items);
    assert!(
        ev.iter()
            .any(|e| e.ends_with(": restarting other before step 2")),
        "{ev:#?}"
    );
    assert!(!ev.iter().any(|e| e.contains("waits until")), "{ev:#?}");
    let start = pos(&ev, "restarting other before step 2");
    let probe = start + ev[start..].iter().position(|e| e == "probe other").unwrap();
    assert!(probe < pos(&ev, "RESUMED cache before step 3"), "{ev:#?}");
}

#[test]
fn a_check_that_fails_after_the_pause_is_a_failed_restart() {
    // only the app's first process gets ready: its restart fails, also after the pause
    let p = plan(
        "",
        Some("cache"),
        "app-check HYDO_FAKE_DEPS=cache HYDO_FAKE_ONCE",
    );
    let c = run(&p, "disk=none | run K=app@1+1 P=cache@1+2");
    let ev = events(&c.items);
    assert!(
        pos(&ev, "RESUMED cache before step 3")
            < pos(&ev, "app: the readiness check of its restart before step 3"),
        "{ev:#?}"
    );
    assert_eq!(
        verdict(&c),
        "HYDO-ORACLE: ERROR app restart failed",
        "{ev:#?}"
    );
}
