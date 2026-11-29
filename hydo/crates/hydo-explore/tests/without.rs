//! `hydo explore --without <kind>` (Milestone 400): an exploration that leaves one fault kind of
//! the manifest's `faults:` out, without a copy of the manifest. Eight onboardings kept such a
//! copy (open items 140, 141, 158, 170, 181, 191, 192 and 196). The VictoriaMetrics example still
//! has its copy, `explore-nocorrupt.yaml`, the same manifest with `corrupt` left out of `faults:`:
//! the manifest with `--without corrupt` must draw its schedules exactly, seed for seed, and no
//! drawn schedule nor shrink candidate may carry a fault of a kind left out.

use crate::support;

use hydo_explore::gen::{Backend, Ex};
use hydo_explore::space::Space;
use support::top;

fn space(rel: &str) -> Space {
    Space::from_path(&top().join(rel)).expect("an example manifest loads")
}

fn ex_of(sp: Space, backend: Backend, opts: &str) -> Ex {
    let mut ex = Ex {
        backend,
        hvm_disk: true,
        hvm_tc: true,
        ..Ex::default()
    };
    sp.apply(&mut ex);
    ex.new_faults = opts.contains('n');
    ex.storage_faults = opts.contains('s');
    ex.corrupt_several = opts.contains('s');
    ex.cluster_faults = opts.contains('c');
    ex.react_fault = opts.contains('r');
    ex
}

const STRATEGIES: [&str; 4] = ["random", "swarm", "swarm-pos", "process"];

/// The first runs of `n` seeds, and the shrink candidates of every 10th, as rendered.
fn draws(ex: &Ex, strategy: &str, n: u64) -> (Vec<String>, Vec<String>) {
    let mut first = Vec::new();
    let mut cands = Vec::new();
    for sd in 1..=n {
        let s = ex.compose_seed(strategy, sd, false);
        let t = ex.render(&s);
        if sd % 10 == 0 {
            let back = ex.parse(&t).expect("a drawn schedule reads back");
            for c in ex.candidates(&back, None) {
                cands.push(ex.render(&c));
            }
        }
        first.push(t);
    }
    (first, cands)
}

/// The guest tokens of a schedule (after its first `|`).
fn guest_tokens(t: &str) -> Vec<String> {
    t.split_once('|')
        .map(|x| x.1)
        .unwrap_or("")
        .split_whitespace()
        .map(String::from)
        .collect()
}

#[test]
fn without_corrupt_draws_what_the_victoriametrics_copy_drew() {
    let dir = "hydo/onboard/examples/victoriametrics/hydo";
    let mut n_g = 0;
    for backend in [Backend::Hvx, Backend::Hvm] {
        for opts in ["", "n", "ns", "nsc", "nr"] {
            let mut sp = space(&format!("{dir}/hydo.yaml"));
            sp.leave_out(&["corrupt".to_string()])
                .expect("corrupt is allowed");
            let with = ex_of(sp, backend, opts);
            let copy = ex_of(
                space(&format!("{dir}/explore-nocorrupt.yaml")),
                backend,
                opts,
            );
            let plain = ex_of(space(&format!("{dir}/hydo.yaml")), backend, opts);
            for strategy in STRATEGIES {
                let (a, ca) = draws(&with, strategy, 200);
                let (b, cb) = draws(&copy, strategy, 200);
                assert_eq!(a, b, "{backend:?} {opts} {strategy}: the first runs");
                assert_eq!(
                    ca, cb,
                    "{backend:?} {opts} {strategy}: the shrink candidates"
                );
                for t in a.iter().chain(&ca) {
                    assert!(!guest_tokens(t).iter().any(|w| w.starts_with("G=")), "{t}");
                }
                // not vacuous: the manifest without the option draws G= with --storage-faults
                let (p, _) = draws(&plain, strategy, 200);
                n_g += p
                    .iter()
                    .filter(|t| guest_tokens(t).iter().any(|w| w.starts_with("G=")))
                    .count();
            }
        }
    }
    assert!(n_g > 50, "G= drawn {n_g} times without --without");
}

/// Pulsar, SurrealDB, Dragonfly, RabbitMQ and Garnet left clock steps out with a copy of their
/// manifest (`faults:` without `clock`): `--without clock` on the manifest itself draws the
/// copy's schedules, and none of them, nor any shrink candidate, steps the clock.
#[test]
fn without_clock_draws_what_a_copy_without_clock_drew() {
    for ex_name in ["pulsar", "surrealdb", "dragonfly", "rabbitmq", "garnet"] {
        let rel = format!("hydo/onboard/examples/{ex_name}/hydo/hydo.yaml");
        let orig = space(&rel);
        // the copy: the same manifest, `clock` left out of faults:
        let mut m = orig.m.clone();
        let kinds: Vec<serde_json::Value> = m["faults"]
            .as_array()
            .expect("a faults: list")
            .iter()
            .filter(|k| k.as_str() != Some("clock"))
            .cloned()
            .collect();
        m["faults"] = serde_json::Value::Array(kinds);
        let copy = Space::new(m, orig.compose.clone()).expect("the copy reads");
        let mut sp = space(&rel);
        sp.leave_out(&["clock".to_string()])
            .expect("clock is allowed");
        let mut steps = 0;
        for opts in ["", "n", "nc"] {
            let with = ex_of(sp.clone(), Backend::Hvx, opts);
            let cp = ex_of(copy.clone(), Backend::Hvx, opts);
            let plain = ex_of(orig.clone(), Backend::Hvx, opts);
            for strategy in STRATEGIES {
                let (a, ca) = draws(&with, strategy, 120);
                let (b, cb) = draws(&cp, strategy, 120);
                assert_eq!(a, b, "{ex_name} {opts} {strategy}");
                assert_eq!(ca, cb, "{ex_name} {opts} {strategy}: candidates");
                for t in a.iter().chain(&ca) {
                    assert!(
                        !guest_tokens(t).iter().any(|w| w.starts_with("T=")),
                        "{ex_name}: {t}"
                    );
                }
                let (p, _) = draws(&plain, strategy, 120);
                steps += p
                    .iter()
                    .filter(|t| guest_tokens(t).iter().any(|w| w.starts_with("T=")))
                    .count();
            }
        }
        assert!(
            steps > 20,
            "{ex_name}: T= drawn {steps} times without --without"
        );
        // the first line says what it left out
        let line = sp.plain(true, "process");
        assert!(
            line.ends_with(" It leaves out clock jumps (--without clock)."),
            "{line}"
        );
        assert!(
            !line.contains("clock jumps,") && !line.contains("clock jumps and"),
            "{line}"
        );
    }
}

#[test]
fn a_kind_faults_does_not_allow_is_refused_with_one_line() {
    // the Iggy example's faults: has no network, and every kind given must be known
    let mut sp = space("hydo/onboard/examples/iggy/hydo/hydo.yaml");
    let e = sp
        .leave_out(&["network".into(), "clocks".into(), "clock".into()])
        .unwrap_err();
    assert_eq!(e.len(), 2, "{e:?}");
    assert!(
        e[0].starts_with(
            "hydo explore: --without network: the project's faults: does not allow network"
        ),
        "{}",
        e[0]
    );
    assert!(
        e[1].starts_with("hydo explore: --without clocks: no such fault kind"),
        "{}",
        e[1]
    );
    // nothing was left out by the refused call
    assert!(sp.has_fault("clock") && sp.without.is_empty());
    // a storage kind of a manifest without faults: is allowed where a service has storage:
    let mut redis = space("hydo/onboard/examples/redis/hydo.yaml");
    let e = redis.leave_out(&["corrupt".into()]).unwrap_err();
    assert!(e[0].contains("does not allow corrupt"), "{e:?}");
}

#[test]
fn without_names_its_kinds_in_the_fault_space_file_only_when_given() {
    let mut sp = space("hydo/onboard/examples/garnet/hydo/hydo.yaml");
    assert!(sp.describe().get("without").is_none());
    sp.leave_out(&["clock".into(), "corrupt".into()]).unwrap();
    let d = sp.describe();
    assert_eq!(d["without"], serde_json::json!(["clock", "corrupt"]));
    assert!(!d["faults"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k == "clock" || k == "corrupt"));
    assert!(!sp.storage_fault_allowed("corrupt") && sp.storage_fault_allowed("powerloss"));
}
