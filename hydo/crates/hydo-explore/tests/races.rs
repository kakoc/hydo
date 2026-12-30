//! `--strategy races` (Milestone 559, tentative number; docs/design/race-finder.md).
//!
//! - It draws no fault: no kill, pause, clock step, power cut or disk fault, and every network
//!   token is lockstep slots alone (`slot,<ms>ms`), for the whole workload.
//! - A front (a service with a port that no service depends on) gets `N=`, a store (one that a
//!   service depends on) `O=<store>:req` or `N=`; the slot is one of RACE_SLOTS_MS.
//! - A composed plan gets a composition with several commands per round (`p` = `q` >= 2).
//! - Every schedule is canonical for hydo-schedule, round-trips through the explorer's parse and
//!   render, passes the controller's names check, and so does every shrink candidate. Its class
//!   is `timing`, and the shrink candidates offer smaller slots and both halves of the window.
//! - The other strategies draw what they drew before: their schedules hold no slot.

use hydo_explore::gen::{Ex, RACE_SLOTS_MS};
use hydo_explore::space::Space;
use hydo_schedule::Schedule;
use serde_json::{json, Value};

fn system(composed: bool) -> Value {
    let mut m = json!({
        "name": "s",
        "services": [
            {"name": "db", "cmd": "a", "ready": "true", "port": 3306},
            {"name": "web", "cmd": "b", "ready": "true", "port": 8001, "depends_on": ["db"]},
        ],
        "workload": {"steps": 20, "run": "true"},
        "invariants": [{"id": "x", "cmd": "true"}],
    });
    if composed {
        m["workload"] = json!({"steps": 20, "timeout": 300});
        m["test"] = json!({
            "parallel": 4, "per_round": 4, "round_ms": 300,
            "commands": [{"name": "start", "kind": "parallel_driver", "run": ["true"]}],
            "checks": [{"name": "limit", "kind": "final", "run": ["true"]}],
        });
    }
    m
}

fn ex(m: &Value) -> Ex {
    let sp = Space::from_text(&serde_json::to_string(m).unwrap(), None).unwrap();
    let mut e = Ex::default();
    sp.apply(&mut e);
    e
}

fn plan(m: &Value) -> hydo_control::Plan {
    let text = serde_json::to_string(m).unwrap();
    let mm = hydo_manifest::from_embedded(&text, None).unwrap();
    hydo_control::Plan::from_manifest(&mm).unwrap()
}

#[test]
fn races_draw_slots_and_no_fault() {
    for composed in [false, true] {
        let m = system(composed);
        let e = ex(&m);
        assert_eq!(
            e.race_ports(),
            (vec!["web".to_string()], vec!["db".to_string()])
        );
        let p = plan(&m);
        let (mut both, mut front, mut store, mut widths) =
            (0, 0, 0, std::collections::BTreeSet::new());
        for seed in 1..=400u64 {
            let s = e.compose_seed("races", seed, false);
            assert_eq!(s.disk, "none");
            assert!(
                s.k.is_none() && s.p.is_none() && s.t.is_none() && s.c.is_none(),
                "{seed}"
            );
            let text = e.render(&s);
            let parsed = Schedule::parse(&text).unwrap_or_else(|er| panic!("{text}: {er}"));
            assert_eq!(parsed.to_string(), text);
            assert_eq!(e.render(&e.parse(&text).unwrap()), text);
            // (the embedded plan of this test has no composer, so only the plain system's
            // schedules go through the names check)
            if !composed {
                hydo_control::names::check(&p, &parsed).unwrap_or_else(|er| panic!("{text}: {er}"));
            }
            assert_eq!(e.finding_class(&s), "timing", "{text}");
            let n = s.n.as_ref().expect("a slot on a port");
            assert_eq!((n.1, n.2), (0, 20), "{text}");
            assert_eq!(n.3.len(), 1);
            assert_eq!(n.3[0].0, "slot");
            assert!(RACE_SLOTS_MS.contains(&n.3[0].1));
            widths.insert(n.3[0].1);
            match (&n.0[..], &s.o) {
                ("web", Some(o)) => {
                    assert_eq!((&o.0[..], &o.3[..]), ("db", "req"));
                    assert_eq!(o.4, n.3);
                    both += 1;
                }
                ("web", None) => front += 1,
                ("db", None) => store += 1,
                x => panic!("{x:?}"),
            }
            if composed {
                let w = s.w.as_ref().expect("a composition");
                assert!(w.contains(",p4,q4,"), "{w}");
            } else {
                assert!(s.w.is_none());
            }
            let cands = e.candidates(&s, None);
            assert!(
                cands.iter().any(|c| c.n.is_none()),
                "{text}: no candidate without N="
            );
            assert!(
                cands
                    .iter()
                    .any(|c| c.n.as_ref().is_some_and(|x| x.1 == 10 && x.2 == 20)),
                "{text}: no candidate with the window's second half"
            );
            for c in &cands {
                let t = e.render(c);
                let pc = Schedule::parse(&t).unwrap_or_else(|er| panic!("candidate {t}: {er}"));
                if !composed {
                    hydo_control::names::check(&p, &pc).unwrap_or_else(|er| panic!("{t}: {er}"));
                }
            }
        }
        assert!(
            both > 150 && front > 60 && store > 60,
            "{both} {front} {store}"
        );
        assert_eq!(widths.len(), RACE_SLOTS_MS.len());
    }
}

#[test]
fn other_strategies_draw_no_slot() {
    let e = ex(&system(true));
    for st in ["random", "swarm", "swarm-pos", "process"] {
        for seed in 1..=300u64 {
            let t = e.render(&e.compose_seed(st, seed, false));
            assert!(!t.contains("slot,"), "{st} {seed}: {t}");
        }
    }
}

#[test]
fn a_slot_shrinks_on_o_too() {
    let e = ex(&system(false));
    let s = e
        .parse("disk=none dseed=0 | run N=web@0-20:slot,20ms O=db@0-20:req:slot,20ms")
        .unwrap();
    let ts: Vec<String> = e.candidates(&s, None).iter().map(|c| e.render(c)).collect();
    for want in [
        "disk=none dseed=0 | run N=web@0-20:slot,20ms",
        "disk=none dseed=0 | run N=web@0-20:slot,20ms O=db@0-20:req:slot,10ms",
        "disk=none dseed=0 | run N=web@0-20:slot,20ms O=db@0-10:req:slot,20ms",
        "disk=none dseed=0 | run N=web@0-20:slot,20ms O=db@10-20:req:slot,20ms",
        "disk=none dseed=0 | run N=web@10-20:slot,20ms O=db@0-20:req:slot,20ms",
        "disk=none dseed=0 | run N=web@0-20:slot,10ms O=db@0-20:req:slot,20ms",
    ] {
        assert!(ts.iter().any(|t| t == want), "no candidate {want}: {ts:#?}");
    }
}

#[test]
fn races_are_refused_without_tc_or_ports() {
    let refusals = |m: &Value| {
        hydo_explore::refuse::refusals(&ex(m), "races", hydo_engine::EngineKind::Kvm, 1, 11)
    };
    assert!(refusals(&system(false)).is_empty());
    // the redis example's faults: lists no network fault, so its image has no tc
    let mut m = system(false);
    m["faults"] = json!(["kill", "pause", "cut"]);
    let r = refusals(&m);
    assert!(
        r.iter().any(|x| x.contains("neither network nor oneway")),
        "{r:?}"
    );
    m["faults"] = json!(["kill", "network"]);
    assert!(refusals(&m).is_empty());
    // no service with a port: nothing to slot
    let mut m = system(false);
    for s in m["services"].as_array_mut().unwrap() {
        s.as_object_mut().unwrap().remove("port");
    }
    let r = refusals(&m);
    assert!(r.iter().any(|x| x.contains("no service")), "{r:?}");
}

/// Milestone 565 (tentative number): `--races-every N`. Every N-th seed of `random` is the seed's
/// schedule of `--strategy races`, and every other seed keeps the schedule it had without the
/// option. The other strategies ignore it.
#[test]
fn race_seeds_mix_into_random() {
    let mut e = ex(&system(true));
    let plain: Vec<String> = (1..=60u64)
        .map(|sd| e.render(&e.compose_seed("random", sd, false)))
        .collect();
    let races: Vec<String> = (1..=60u64)
        .map(|sd| e.render(&e.compose_seed("races", sd, false)))
        .collect();
    let swarm: Vec<String> = (1..=60u64)
        .map(|sd| e.render(&e.compose_seed("swarm", sd, false)))
        .collect();
    e.races_every = 4;
    for sd in 1..=60u64 {
        let i = (sd - 1) as usize;
        let t = e.render(&e.compose_seed("random", sd, false));
        assert_eq!(e.race_seed("random", sd), sd % 4 == 0);
        if sd % 4 == 0 {
            assert_eq!(t, races[i], "seed {sd}");
            assert!(t.contains(":slot,"), "seed {sd}: {t}");
        } else {
            assert_eq!(t, plain[i], "seed {sd}");
        }
        assert_eq!(e.render(&e.compose_seed("swarm", sd, false)), swarm[i]);
    }
    e.races_every = 1;
    for sd in 1..=20u64 {
        assert_eq!(
            e.render(&e.compose_seed("random", sd, false)),
            races[(sd - 1) as usize]
        );
    }
}

#[test]
fn races_every_is_an_option_of_random_and_an_epoch_default() {
    use hydo_explore::args::parse;
    use hydo_explore::run::{races_every_of, races_note};
    let argv = |x: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = ["--image", "i", "--out", "o"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        v.extend(x.iter().map(|s| s.to_string()));
        v
    };
    let a = parse(&argv(&[])).unwrap();
    assert_eq!(races_every_of(&a, 11), 0);
    assert_eq!(races_every_of(&a, 12), hydo_image::EXPLORE_RACES_EVERY);
    let a = parse(&argv(&["--races-every", "3"])).unwrap();
    assert_eq!((races_every_of(&a, 11), races_every_of(&a, 12)), (3, 3));
    let a = parse(&argv(&["--races-every", "0"])).unwrap();
    assert_eq!(races_every_of(&a, 12), 0);
    // the other strategies draw as before, at every epoch
    let a = parse(&argv(&["--strategy", "swarm"])).unwrap();
    assert_eq!(races_every_of(&a, 12), 0);
    let e = parse(&argv(&["--strategy", "swarm", "--races-every", "4"])).unwrap_err();
    assert!(e.contains("goes with the strategy random"), "{e}");
    assert!(parse(&argv(&["--races-every", "-1"])).is_err());
    assert!(races_note(4, true).contains("every 4th seed (4, 8, 12, ...)"));
    assert!(races_note(4, true).contains("--races-every 0"));
    assert!(races_note(1, false).contains("every seed draws no fault"));
    assert!(races_note(2, false).contains("every 2nd seed"));
}
