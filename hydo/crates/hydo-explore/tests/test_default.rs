//! Milestone 461 (tentative number): `hydo explore` of a test program on one vCPU without an
//! option that varies its timing draws `--preempt --timing` (`run::test_default_applies`).
//!
//! - Without the default, every seed of such an exploration renders the same schedule, so the
//!   exploration ran one run many times.
//! - With `--preempt --timing`, the seeds render different schedules.
//! - The default does not apply to a system, to a test whose manifest lists fault kinds, on
//!   several vCPUs, to a sweep or a given schedule, or when an option that varies the timing is
//!   given.

use hydo_explore::args;
use hydo_explore::gen::Ex;
use hydo_explore::run::test_default_applies;
use hydo_explore::space::Space;
use serde_json::{json, Value};

fn test_program(faults: Option<Value>) -> Value {
    let mut m = json!({
        "name": "t",
        "workload": {"kind": "test", "steps": 1, "run": "/bin/pkg.test"},
        "invariants": [{"id": "x", "cmd": "true"}],
    });
    if let Some(f) = faults {
        m["faults"] = f;
    }
    m
}

fn system() -> Value {
    json!({
        "name": "s",
        "services": [{"name": "db", "cmd": "a", "ready": "true", "port": 1}],
        "workload": {"steps": 30, "run": "true"},
        "invariants": [{"id": "x", "cmd": "true"}],
    })
}

fn space(m: &Value) -> Space {
    Space::from_text(&serde_json::to_string(m).unwrap(), None).unwrap()
}

fn a(extra: &[&str]) -> args::Args {
    let mut v: Vec<String> = ["--image", "i.img", "--out", "o", "--seeds", "1-60"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(extra.iter().map(|s| s.to_string()));
    args::parse(&v).unwrap()
}

fn renders(sp: &Space, timing: bool) -> Vec<String> {
    let mut e = Ex::default();
    sp.clone().apply(&mut e);
    e.timing = timing;
    e.preempt = timing;
    (1..=60)
        .map(|sd| e.render(&e.compose_seed("random", sd, false)))
        .collect()
}

#[test]
fn a_test_program_without_timing_options_gets_preempt_and_timing() {
    let sp = space(&test_program(None));
    assert!(test_default_applies(&a(&[]), Some(&sp)));
    let plain = renders(&sp, false);
    assert!(
        plain.iter().all(|s| *s == plain[0]),
        "without the default every seed draws one schedule: {plain:?}"
    );
    let drawn = renders(&sp, true);
    let mut kinds = drawn.clone();
    kinds.sort();
    kinds.dedup();
    assert!(kinds.len() > 30, "{kinds:?}");
}

#[test]
fn the_default_stays_off_where_something_else_is_explored() {
    let sp = space(&test_program(None));
    for given in [
        &["--timing"][..],
        &["--preempt"],
        &["--vcpus", "2"],
        &["--vcpus", "2", "--turns"],
        &["--pause-workload"],
        &["--pause-thread", "t"],
        &["--schedule", "disk=none | run"],
        &["--vcpus", "2", "--sweep", "turns"],
    ] {
        assert!(!test_default_applies(&a(given), Some(&sp)), "{given:?}");
    }
    assert!(!test_default_applies(&a(&[]), Some(&space(&system()))));
    let with_faults = space(&test_program(Some(json!(["pause"]))));
    assert!(!test_default_applies(&a(&[]), Some(&with_faults)));
    assert!(!test_default_applies(&a(&[]), None));
}
