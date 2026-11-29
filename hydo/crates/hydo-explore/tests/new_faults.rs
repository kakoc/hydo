//! Milestone 401: three faults that the explorer draws by itself.
//!
//! - Graceful stops: for a manifest whose `faults:` has `term`, a share of the schedules' `K=`
//!   stop gracefully (`K=...:term`), and with `--reactive fault` a share of the fault reactions
//!   are `term-<svc>`. A manifest without `term` draws what it drew before.
//! - Membership changes: with `--cluster-faults`, a group with `remove:` gets `J=` removals, half
//!   of them aimed at a member that the schedule has down then; with `add:` some add it again.
//! - `--setup-faults`: a walking image gets reactions to the writes of its setup steps.
//!
//! Every schedule is canonical for hydo-schedule, round-trips through the explorer's parse and
//! render, and passes the controller's names check; so does every shrink candidate.

use hydo_explore::gen::Ex;
use hydo_explore::space::Space;
use hydo_schedule::Schedule;
use serde_json::{json, Value};

fn manifest(faults: &[&str], remove: bool, add: bool) -> Value {
    let mut g = json!({"name": "nodes", "services": ["n1", "n2", "n3"], "primary": "leader"});
    if remove {
        g["remove"] = json!("drop \"$HYDO_MEMBER\"");
    }
    if add {
        g["add"] = json!("join \"$HYDO_MEMBER\"");
    }
    let svc = |n: &str, i: u32| {
        json!({"name": n, "cmd": "x", "ready": "true", "port": 1, "addr": format!("10.89.0.1{i}"),
               "storage": {"dir": format!("vol/{n}"), "size_mib": 64}})
    };
    json!({
        "name": "t",
        "network": "bridge",
        "data": {"size_mib": 512, "dirs": ["vol/n1", "vol/n2", "vol/n3"]},
        "services": [svc("n1", 1), svc("n2", 2), svc("n3", 3)],
        "groups": [g],
        "workload": {"steps": 30, "run": "true"},
        "invariants": [{"id": "x", "cmd": "true"}],
        "faults": faults,
    })
}

const ALL: [&str; 9] = [
    "kill",
    "pause",
    "network",
    "oneway",
    "cut",
    "clock",
    "corrupt",
    "powerloss",
    "term",
];

fn ex(m: &Value, f: impl Fn(&mut Ex)) -> Ex {
    let sp = Space::from_text(&serde_json::to_string(m).unwrap(), None).unwrap();
    let mut e = Ex::default();
    sp.apply(&mut e);
    f(&mut e);
    e
}

fn plan(m: &Value) -> hydo_control::Plan {
    let text = serde_json::to_string(m).unwrap();
    let mm = hydo_manifest::from_embedded(&text, None).unwrap();
    hydo_control::Plan::from_manifest(&mm).unwrap()
}

/// Every rendered schedule and shrink candidate is canonical and passes the names check.
fn sound(e: &Ex, p: &hydo_control::Plan, s: &hydo_explore::sched::S) -> String {
    let text = e.render(s);
    let parsed = Schedule::parse(&text).unwrap_or_else(|x| panic!("{text}: {x}"));
    assert_eq!(parsed.to_string(), text);
    assert_eq!(e.render(&e.parse(&text).unwrap()), text);
    hydo_control::names::check(p, &parsed).unwrap_or_else(|x| panic!("{text}: {x}"));
    for c in e.candidates(s, None) {
        let t = e.render(&c);
        let pc = Schedule::parse(&t).unwrap_or_else(|x| panic!("candidate {t}: {x}"));
        hydo_control::names::check(p, &pc).unwrap_or_else(|x| panic!("candidate {t}: {x}"));
    }
    text
}

#[test]
fn graceful_stops_come_only_with_term_and_change_only_kills_and_reactions() {
    let without: Vec<&str> = ALL.iter().copied().filter(|k| *k != "term").collect();
    let (m0, m1) = (
        manifest(&without, false, false),
        manifest(&ALL, false, false),
    );
    let react = |e: &mut Ex| {
        e.react_fault = true;
        e.react_events = vec!["ev.acked".into()];
    };
    let (off, on) = (ex(&m0, react), ex(&m1, react));
    let p = plan(&m1);
    let (mut kt, mut rt) = (0, 0);
    for st in ["random", "swarm", "swarm-pos", "process"] {
        for seed in 1..=400u64 {
            let base = off.compose_seed(st, seed, false);
            let s = on.compose_seed(st, seed, false);
            let mut rest = s.clone();
            rest.kt = false;
            rest.a = base.a.clone();
            if s.a.iter().any(|a| a.action.starts_with("term-")) {
                // a reaction that a graceful stop took is no power cut, so the disk stays
                rest.disk = base.disk.clone();
            }
            assert_eq!(
                rest, base,
                "{st} {seed}: only the K= stop and the reactions change"
            );
            if s.kt {
                assert!(s.k.is_some());
                kt += 1;
            }
            for (a, b) in s.a.iter().zip(&base.a) {
                if a.action.starts_with("term-") {
                    assert_eq!((&a.event, a.at, a.nth), (&b.event, b.at, b.nth));
                    rt += 1;
                }
            }
            let text = sound(&on, &p, &s);
            if s.kt {
                assert!(text.contains(":term"), "{text}");
            }
        }
    }
    assert!(kt > 100, "graceful K= drawn {kt} times");
    assert!(rt > 50, "graceful reactions drawn {rt} times");
}

#[test]
fn membership_changes_come_with_remove_and_cluster_faults() {
    let m0 = manifest(&ALL, false, false);
    let m1 = manifest(&ALL, true, false);
    let m2 = manifest(&ALL, true, true);
    let opts = |e: &mut Ex| {
        e.cluster_faults = true;
        e.storage_faults = true;
    };
    let base_ex = ex(&m0, opts);
    let (rm, both) = (ex(&m1, opts), ex(&m2, opts));
    let (p1, p2) = (plan(&m1), plan(&m2));
    let no_cluster = ex(&m1, |e| e.storage_faults = true);
    let (mut j, mut aimed, mut back) = (0, 0, 0);
    for st in ["random", "process"] {
        for seed in 1..=600u64 {
            let base = base_ex.compose_seed(st, seed, false);
            assert!(no_cluster.compose_seed(st, seed, false).j.is_none());
            for (e, p) in [(&rm, &p1), (&both, &p2)] {
                let s = e.compose_seed(st, seed, false);
                let mut rest = s.clone();
                rest.j = None;
                assert_eq!(rest, base, "{st} {seed}: only J= changes");
                if let Some((t, at, b)) = &s.j {
                    j += 1;
                    if b.is_some() {
                        back += 1;
                        assert!(std::ptr::eq(e, &both), "an add again needs add:");
                    }
                    // a removal while the member is down: the same member as the L= or K=
                    let down =
                        s.l.as_ref()
                            .is_some_and(|l| l.0 == *t && *at >= l.1 && *at < l.1 + l.2)
                            || s.k
                                .as_ref()
                                .is_some_and(|k| k.0 == *t && *at >= k.1 && *at < k.1 + k.2);
                    aimed += down as usize;
                }
                sound(e, p, &s);
            }
        }
    }
    assert!(j > 300, "J= drawn {j} times");
    assert!(aimed > 50, "J= aimed at a down member {aimed} times");
    assert!(back > 30, "J= with an add again {back} times");
}

#[test]
fn a_removal_shrinks_by_going_by_staying_out_and_towards_one_member() {
    let m = manifest(&ALL, true, true);
    let e = ex(&m, |e| e.cluster_faults = true);
    let s = e
        .parse("disk=none dseed=0 | run L=n2@5+3 J=nodes.majority@6+2")
        .unwrap();
    let cands: Vec<String> = e.candidates(&s, None).iter().map(|c| e.render(c)).collect();
    for want in [
        "disk=none dseed=0 | run L=n2@5+3",
        "disk=none dseed=0 | run L=n2@5+3 J=nodes.majority@6",
        "disk=none dseed=0 | run L=n2@5+3 J=nodes.one@6+2",
        "disk=none dseed=0 | run J=nodes.majority@6+2",
    ] {
        assert!(
            cands.iter().any(|c| c == want),
            "no candidate {want}: {cands:#?}"
        );
    }
    // a member's name stays a member's name; a graceful stop drops with its K=
    let s = e
        .parse("disk=none dseed=0 | run K=n1@3+2:term J=n2@4")
        .unwrap();
    assert!(s.kt);
    let cands: Vec<String> = e.candidates(&s, None).iter().map(|c| e.render(c)).collect();
    assert!(
        cands.iter().any(|c| c == "disk=none dseed=0 | run J=n2@4"),
        "{cands:#?}"
    );
    assert!(
        cands
            .iter()
            .any(|c| c == "disk=none dseed=0 | run K=n1@3+2:term"),
        "{cands:#?}"
    );
    assert!(cands
        .iter()
        .any(|c| c == "disk=none dseed=0 | run K=n1@3+1:term J=n2@4"));
}

#[test]
fn the_space_leaves_out_what_the_manifest_does_not_allow() {
    // without term, a graceful stop goes; without remove:, a removal goes
    let m = manifest(&ALL[..8], false, false);
    let e = ex(&m, |_| {});
    let s = e
        .parse("disk=none dseed=0 | run K=n1@3+2:term J=n2@4 A=ev:term-n3")
        .unwrap();
    assert_eq!(e.render(&s), "disk=none dseed=0 | run");
    // with remove: but no add:, a removal stays without its add again
    let m = manifest(&ALL, true, false);
    let e = ex(&m, |_| {});
    let s = e.parse("disk=none dseed=0 | run J=n2@4+2").unwrap();
    assert_eq!(e.render(&s), "disk=none dseed=0 | run");
    let s = e
        .parse("disk=none dseed=0 | run J=n2@4 K=n1@3+2:term")
        .unwrap();
    assert_eq!(e.render(&s), "disk=none dseed=0 | run K=n1@3+2:term J=n2@4");
}

#[test]
fn the_names_check_refuses_removals_without_remove_or_add() {
    let p = plan(&manifest(&ALL, true, false));
    let check = |t: &str| hydo_control::names::check(&p, &Schedule::parse(t).unwrap());
    assert!(check("disk=none | run J=n2@4").is_ok());
    assert!(check("disk=none | run J=nodes.primary@4").is_ok());
    let e = check("disk=none | run J=n2@4+2").unwrap_err();
    assert!(e.contains("no add: command"), "{e}");
    let p = plan(&manifest(&ALL, false, false));
    let e = hydo_control::names::check(&p, &Schedule::parse("disk=none | run J=n2@4").unwrap())
        .unwrap_err();
    assert!(e.contains("no group with remove:"), "{e}");
}

/// `--setup-faults`: a walking manifest with setup steps gets reactions to the k-th write of its
/// setup, and nothing else of a seed's schedule changes; a manifest without a walk draws nothing.
#[test]
fn setup_faults_react_to_the_writes_of_the_setup() {
    let m = json!({
        "name": "w",
        "network": "bridge",
        "services": [{"name": "server", "cmd": "x", "ready": "true", "port": 3000, "addr": "10.89.0.11"}],
        "browser": {"explore": {
            "start": "http://10.89.0.11:3000/",
            "steps": 4,
            "actions": 5,
            "setup": [
                {"open": "/sign_up"}, {"fill": "Name", "with": "a"}, {"click": "Register"},
                {"open": "/new"}, {"click": "Create"}, {"see": "done"}
            ]
        }},
        "faults": ["kill", "pause", "network", "cut", "clock"],
    });
    let off = ex(&m, |_| {});
    let on = ex(&m, |e| e.setup_faults = true);
    assert!(on.walks());
    let p = plan(&m);
    let mut n = 0;
    let mut ks = std::collections::BTreeSet::new();
    for st in ["random", "process"] {
        for seed in 1..=300u64 {
            let base = off.compose_seed(st, seed, false);
            let s = on.compose_seed(st, seed, false);
            let set: Vec<_> =
                s.a.iter()
                    .filter(|a| a.event == "walk.setup_acked")
                    .collect();
            if set.is_empty() {
                assert_eq!(s, base, "{st} {seed}");
                continue;
            }
            n += 1;
            assert_eq!(set.len(), 1);
            assert!((1..=2).contains(&set[0].nth), "{:?}", set[0]);
            ks.insert(set[0].nth);
            assert!(set[0].action == "cut" || set[0].action == "kill-server");
            if set[0].action == "cut" {
                assert_eq!(s.disk, "cut");
            }
            sound(&on, &p, &s);
        }
    }
    assert!(n > 150, "setup faults drawn {n} times");
    assert_eq!(ks.len(), 2);
}
