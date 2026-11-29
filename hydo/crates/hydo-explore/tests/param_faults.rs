//! `faults:` and a messages check's claims from build parameters (Milestone 400). The Pulsar
//! onboarding wrote `after_ack: "{{afterack}}"`, which `hydo build` took, and `hydo explore`
//! refused the image (`claims.after_ack: one of allowed, no-redelivery, not '{{afterack}}'`);
//! the SurrealDB onboarding wrote `faults: [..., "{{clockfault}}"]` and met the same refusal
//! (open items 140 and 181). RocketMQ kept a second manifest, `hydo-offsets.yaml`, for one more
//! claim (open item 196). The explorer now reads `faults:` and the claims with the image's
//! parameter values, as it reads `guest:` since Milestone 303.

use crate::support;

use hydo_explore::gen::{Backend, Ex};
use hydo_explore::space::Space;
use serde_json::{json, Value};
use std::path::Path;
use support::top;

/// A copy of an example's hydo/ folder in `dir`, with its hydo.yaml changed by `f`.
fn copy_with(example: &str, dir: &Path, f: impl Fn(&mut Value)) -> std::path::PathBuf {
    let src = top().join(format!("hydo/onboard/examples/{example}/hydo"));
    let dst = dir.join(example);
    copy_dir(&src, &dst);
    let p = dst.join("hydo.yaml");
    let mut m = hydo_manifest::parse_text(&std::fs::read_to_string(&p).unwrap(), "hydo.yaml", true)
        .unwrap();
    f(&mut m);
    std::fs::write(&p, serde_json::to_string_pretty(&m).unwrap()).unwrap();
    p
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hydo-explore-params-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The messages checks' claims of a space, by id.
fn claims(sp: &Space) -> Vec<(String, Value)> {
    sp.m["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c.get("claims").is_some())
        .map(|c| (c["id"].as_str().unwrap().to_string(), c["claims"].clone()))
        .collect()
}

#[test]
fn rocketmq_s_second_manifest_is_one_parameter() {
    let dir = scratch("rocketmq");
    let p = copy_with("rocketmq", &dir, |m| {
        m["params"]["afterack"] = json!("");
        for c in m["checks"].as_array_mut().unwrap() {
            if c["type"] == "messages" {
                c["claims"]["after_ack"] = json!("{{afterack}}");
            }
        }
    });
    // the --manifest path (and the explorer's corpus): the defaults, so no claim
    let sp = Space::from_path(&p).expect("the manifest with a claim from a parameter reads");
    let main =
        Space::from_path(&top().join("hydo/onboard/examples/rocketmq/hydo/hydo.yaml")).unwrap();
    assert_eq!(claims(&sp), claims(&main));
    // an image built with --set afterack=no-redelivery: hydo-offsets.yaml's claims
    let text = std::fs::read_to_string(&p).unwrap();
    let built = Space::from_text_params(
        &text,
        sp.compose.clone(),
        &[("afterack".into(), "no-redelivery".into())],
    )
    .expect("the image's manifest reads with its parameter values");
    let offsets =
        Space::from_path(&top().join("hydo/onboard/examples/rocketmq/hydo/hydo-offsets.yaml"))
            .unwrap();
    assert_eq!(claims(&built), claims(&offsets));
    assert!(claims(&built)
        .iter()
        .all(|(_, c)| c["after_ack"] == "no-redelivery"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn surrealdb_s_clock_steps_are_one_parameter() {
    let dir = scratch("surrealdb");
    let p = copy_with("surrealdb", &dir, |m| {
        let obj = m.as_object_mut().unwrap();
        obj.entry("params")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .unwrap()
            .insert("clockfault".into(), json!("clock"));
        let f: Vec<Value> = obj["faults"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| {
                if k == "clock" {
                    json!("{{clockfault}}")
                } else {
                    k.clone()
                }
            })
            .collect();
        obj.insert("faults".into(), Value::Array(f));
    });
    let main =
        Space::from_path(&top().join("hydo/onboard/examples/surrealdb/hydo/hydo.yaml")).unwrap();
    // the default: the manifest's own kinds
    let sp = Space::from_path(&p).expect("faults: with a parameter reads");
    assert_eq!(sp.faults, main.faults);
    let text = std::fs::read_to_string(&p).unwrap();
    let none = Space::from_text_params(
        &text,
        sp.compose.clone(),
        &[("clockfault".into(), "".into())],
    )
    .expect("an empty kind is left out");
    assert!(!none.has_fault("clock"), "{:?}", none.faults);
    // two kinds from one value
    let two = Space::from_text_params(
        &text,
        sp.compose.clone(),
        &[("clockfault".into(), "clock, freeze".into())],
    )
    .unwrap();
    assert!(
        two.has_fault("clock") && two.has_fault("freeze"),
        "{:?}",
        two.faults
    );
    // the image built without clock steps draws what --without clock draws on the manifest
    let mut without = main.clone();
    without.leave_out(&["clock".into()]).unwrap();
    let ex = |sp: Space| {
        let mut ex = Ex {
            backend: Backend::Hvx,
            ..Ex::default()
        };
        sp.apply(&mut ex);
        ex.new_faults = true;
        ex
    };
    let (a, b) = (ex(none), ex(without));
    for strategy in ["random", "swarm", "process"] {
        for sd in 1..=150 {
            assert_eq!(
                a.render(&a.compose_seed(strategy, sd, false)),
                b.render(&b.compose_seed(strategy, sd, false)),
                "{strategy} {sd}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
