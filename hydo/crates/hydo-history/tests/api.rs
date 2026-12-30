//! Milestone 571 (tentative number): the API consistency checker (`type: api-consistency`,
//! hydo_history::api). Each test is a small history of what concurrent clients of an HTTP API
//! sent and got back; each anomaly has a test that finds it and one that must not.

use hydo_history::py::{json_loads, PyVal};
use hydo_history::{parse_sources, run_checks, Outcome};

/// A history `api` from lines `<process> <type> <f> <args>`, one record per line in order.
fn hist(lines: &[&str]) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let mut it = l.splitn(3, ' ');
        let (p, ty, rest) = (
            it.next().unwrap(),
            it.next().unwrap(),
            it.next().unwrap_or(""),
        );
        out.push_str(&format!(
            "HYDO-HIST api {p} {ty} {} {rest}\n",
            (i + 1) * 10_000_000
        ));
    }
    out
}

/// Each property's status and summary.
fn props(lines: &[&str]) -> Vec<(String, Outcome, String, String)> {
    let spec =
        json_loads(r#"{"id":"api.r0","type":"api-consistency","history":"api","msg":"the API"}"#)
            .unwrap();
    let srcs = [("w".to_string(), hist(lines))];
    let r = run_checks(&srcs, None, hydo_history::DEFAULT_BUDGET, Some(&[spec])).unwrap();
    r.checks
        .iter()
        .map(|c| {
            (
                c.id.clone(),
                c.status,
                c.summary.clone(),
                c.explanation.clone(),
            )
        })
        .collect()
}

fn status(lines: &[&str], prop: &str) -> (Outcome, String, String) {
    let id = format!("api.r0.{prop}");
    let p = props(lines);
    let (_, s, sum, ex) = p
        .into_iter()
        .find(|x| x.0 == id)
        .unwrap_or_else(|| panic!("no {id}"));
    (s, sum, ex)
}

fn bad(lines: &[&str]) -> Vec<String> {
    props(lines)
        .into_iter()
        .filter(|x| x.1 != Outcome::Ok)
        .map(|x| format!("{} {}", x.0, x.2))
        .collect()
}

/// A clean history: creates, updates, concurrent reads, a delete, and a final read-back whose
/// list agrees.
const CLEAN: &[&str] = &[
    "1.0 invoke create o1 v0",
    "1.0 ok create o1 v0",
    "1.0 invoke create o2 w0",
    "1.0 ok create o2 w0",
    "1.1 invoke update o1 v1",
    "1.2 invoke get o1",
    // the read overlaps the update: either value is fine
    "1.2 ok get o1 v0",
    "1.1 ok update o1 v1",
    "1.2 invoke get o1",
    "1.2 ok get o1 v1",
    "1.3 invoke delete o2",
    "1.3 ok delete o2",
    "1.2 invoke get o2",
    "1.2 ok get o2 nil",
    "final invoke get o1",
    "final ok get o1 v1",
    "final invoke get o2",
    "final ok get o2 nil",
    "final invoke list",
    "final ok list o1=v1",
];

#[test]
fn a_clean_history_holds_every_property() {
    assert_eq!(bad(CLEAN), Vec::<String>::new());
    let p = props(CLEAN);
    let names: Vec<&str> = p.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(
        names,
        [
            "api.r0.fresh-reads",
            "api.r0.monotonic-reads",
            "api.r0.deletes-stay",
            "api.r0.no-lost-updates",
            "api.r0.list-agrees"
        ]
    );
    // no versions: lost updates are not judged, and the summary says why
    assert!(p[3].2.starts_with("not judged"), "{}", p[3].2);
    assert!(p[0].2.contains("(5 judged)"), "{}", p[0].2);
    assert!(p[4].2.contains("(2 judged)"), "{}", p[4].2);
}

#[test]
fn a_stale_read_after_an_acknowledged_update() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke update o1 v1",
        "1.1 ok update o1 v1",
        "1.2 invoke get o1",
        "1.2 ok get o1 v0",
    ];
    let (s, sum, ex) = status(&h, "fresh-reads");
    assert_eq!(s, Outcome::Violation);
    assert!(
        sum.contains(
            "a stale read of o1: a read returned v0, but v1 was acknowledged before the read began"
        ),
        "{sum}"
    );
    // the requests with their times and values
    assert!(
        ex.contains("update of o1 to v1 by client 1.1 (t=0.03-0.04s, ok)"),
        "{ex}"
    );
    assert!(
        ex.contains("read of o1 returned v0 by client 1.2 (t=0.05-0.06s, ok)"),
        "{ex}"
    );
    // the summary is not repeated in the explanation
    assert!(!ex.contains("a stale read"), "{ex}");
    // the same read while the update is still in flight is fine
    let h2 = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke update o1 v1",
        "1.2 invoke get o1",
        "1.1 ok update o1 v1",
        "1.2 ok get o1 v0",
    ];
    assert_eq!(bad(&h2), Vec::<String>::new());
}

#[test]
fn an_acknowledged_create_that_a_later_read_does_not_find() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.2 invoke get o1",
        "1.2 ok get o1 nil",
    ];
    let (s, sum, _) = status(&h, "fresh-reads");
    assert_eq!(s, Outcome::Violation);
    assert!(
        sum.contains("an acknowledged create of o1 is not visible"),
        "{sum}"
    );
}

#[test]
fn unknown_outcomes_and_failures_make_no_finding() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        // a timeout: it may take effect later or never
        "1.1 invoke update o1 v1",
        "1.1 info update o1 v1",
        // a refused update had no effect
        "1.3 invoke update o1 v2",
        "1.3 fail update o1 v2",
        "1.2 invoke get o1",
        "1.2 ok get o1 v0",
        "1.2 invoke get o1",
        "1.2 ok get o1 v1",
        "1.2 invoke get o1",
        // back to v0 after v1 would be a finding only if v1 had begun after v0 was acknowledged
        // and v0 was written again; values are unique, so v1 stays the newest seen
        "1.2 ok get o1 v1",
    ];
    assert_eq!(bad(&h), Vec::<String>::new());
}

#[test]
fn reads_that_go_back_in_time() {
    // the update is in flight for both reads, so each read alone may see either value; one
    // after the other, they may not go back
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke update o1 v1",
        "1.2 invoke get o1",
        "1.2 ok get o1 v1",
        "1.3 invoke get o1",
        "1.3 ok get o1 v0",
        "1.1 ok update o1 v1",
    ];
    let (s, sum, ex) = status(&h, "monotonic-reads");
    assert_eq!(s, Outcome::Violation, "{sum}");
    assert!(sum.contains("reads of o1 went back in time: a read returned v1, and a read that began after it ended returned the older v0"), "{sum}");
    assert!(ex.contains("by client 1.2"), "{ex}");
    assert!(ex.contains("by client 1.3"), "{ex}");
    assert_eq!(status(&h, "fresh-reads").0, Outcome::Ok);
}

#[test]
fn a_deleted_object_that_comes_back() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke delete o1",
        "1.1 ok delete o1",
        "final invoke get o1",
        "final ok get o1 v0",
    ];
    let (s, sum, ex) = status(&h, "deletes-stay");
    assert_eq!(s, Outcome::Violation);
    assert!(
        sum.contains("o1 came back after its delete was acknowledged"),
        "{sum}"
    );
    assert!(ex.contains("the read-back after the faults"), "{ex}");
    // a read that sees the delete in flight, then the object again
    let h2 = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke delete o1",
        "1.2 invoke get o1",
        "1.2 ok get o1 nil",
        "1.3 invoke get o1",
        "1.3 ok get o1 v0",
        "1.1 ok delete o1",
    ];
    let (s, sum, _) = status(&h2, "deletes-stay");
    assert_eq!(s, Outcome::Violation, "{sum}");
    assert!(sum.contains("came back"), "{sum}");
    // a delete in flight while the object is read is fine
    let h3 = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke delete o1",
        "1.2 invoke get o1",
        "1.2 ok get o1 v0",
        "1.2 invoke get o1",
        "1.2 ok get o1 nil",
        "1.1 ok delete o1",
    ];
    assert_eq!(bad(&h3), Vec::<String>::new());
}

#[test]
fn lost_updates_only_when_the_app_claims_versions() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0@1",
        "1.1 invoke get o1",
        "1.1 ok get o1 v0@1",
        "1.2 invoke get o1",
        "1.2 ok get o1 v0@1",
        "1.1 invoke update o1 v1 if=1",
        "1.2 invoke update o1 v2 if=1",
        "1.1 ok update o1 v1@2 if=1",
        "1.2 ok update o1 v2@2 if=1",
    ];
    let (s, sum, ex) = status(&h, "no-lost-updates");
    assert_eq!(s, Outcome::Violation);
    assert!(
        sum.contains(
            "a lost update of o1: two updates that both named version 1 were both acknowledged"
        ),
        "{sum}"
    );
    assert!(
        ex.contains("update of o1 to v1 naming version 1, answered with version 2 by client 1.1"),
        "{ex}"
    );
    // one refused with a conflict: no finding
    let mut h2 = h.to_vec();
    h2[9] = "1.2 fail update o1 v2 if=1";
    assert_eq!(bad(&h2), Vec::<String>::new());
    let (_, sum, _) = status(&h2, "no-lost-updates");
    assert!(sum.contains("(1 judged)"), "{sum}");
    // the same race without versions is no finding: the app makes no promise
    let h3 = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke update o1 v1",
        "1.2 invoke update o1 v2",
        "1.1 ok update o1 v1",
        "1.2 ok update o1 v2",
    ];
    assert_eq!(bad(&h3), Vec::<String>::new());
}

#[test]
fn the_final_list_against_the_final_reads() {
    // the list misses o1, which its read finds
    let missing = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.0 invoke create o3 x0",
        "1.0 ok create o3 x0",
        "final invoke get o1",
        "final ok get o1 v0",
        "final invoke get o3",
        "final ok get o3 x0",
        "final invoke list",
        "final ok list o3=x0",
    ];
    let (s, sum, _) = status(&missing, "list-agrees");
    assert_eq!(s, Outcome::Violation, "{sum}");
    assert!(
        sum.contains("the list does not show o1, which a read of it found with v0"),
        "{sum}"
    );
    let mut h = CLEAN.to_vec();
    // a list that shows none of the objects is not judged (a page or a filter)
    h[19] = "final ok list";
    let (s, sum, _) = status(&h, "list-agrees");
    assert_eq!(s, Outcome::Ok, "{sum}");
    assert!(sum.contains("not judged"), "{sum}");
    // an older value in the list
    h[19] = "final ok list o1=v0";
    let (s, sum, _) = status(&h, "list-agrees");
    assert_eq!(s, Outcome::Violation);
    assert!(
        sum.contains("the list shows o1 with v0, but a read of it returned v1"),
        "{sum}"
    );
    // a deleted object still listed
    h[19] = "final ok list o1=v1 o2=w0";
    let (s, sum, _) = status(&h, "list-agrees");
    assert_eq!(s, Outcome::Violation);
    assert!(sum.contains("the list still shows o2"), "{sum}");
    // a list that shows objects without their values judges presence only
    h[19] = "final ok list o1=?";
    assert_eq!(status(&h, "list-agrees").0, Outcome::Ok);
}

#[test]
fn values_that_no_write_sent_are_counted_not_judged() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke update o1 v1",
        "1.1 ok update o1 v1",
        "1.2 invoke get o1",
        "1.2 ok get o1 zzz",
    ];
    assert_eq!(bad(&h), Vec::<String>::new());
}

#[test]
fn the_verdict_names_the_property() {
    let h = [
        "1.0 invoke create o1 v0",
        "1.0 ok create o1 v0",
        "1.1 invoke update o1 v1",
        "1.1 ok update o1 v1",
        "1.2 invoke get o1",
        "1.2 ok get o1 v0",
    ];
    let spec =
        json_loads(r#"{"id":"api.r0","type":"api-consistency","history":"api","msg":"the API"}"#)
            .unwrap();
    let srcs = [("w".to_string(), hist(&h))];
    let r = run_checks(&srcs, None, hydo_history::DEFAULT_BUDGET, Some(&[spec])).unwrap();
    let v = r.verdict.unwrap();
    assert!(
        v.starts_with("HYDO-ORACLE: VIOLATION [api.r0.fresh-reads] a stale read of o1"),
        "{v}"
    );
    // one HYDO-ASSERT record per property
    let asserts = r
        .records
        .iter()
        .filter(|l| l.starts_with("HYDO-ASSERT {"))
        .count();
    assert_eq!(asserts, 5);
    // a single check through run_check: the first violated property
    let (ev, _, _) = parse_sources(&srcs).unwrap();
    let spec = json_loads(r#"{"id":"api.r0","type":"api-consistency","history":"api"}"#).unwrap();
    let one = hydo_history::run_check(&ev, &spec, 1).unwrap();
    assert_eq!(one.status, Outcome::Violation);
    let _ = PyVal::None;
}

#[test]
fn a_declared_check_with_a_failed_read_back_is_an_error() {
    let mut text = String::from(
        "HYDO-CHECK {\"id\":\"api.r0\",\"type\":\"api-consistency\",\"history\":\"api\",\"final\":\"hydo-drive api-final\"}\n",
    );
    text.push_str(&hist(CLEAN));
    text.push_str("HYDO-CHECK-FINAL {\"id\":\"api.r0\",\"rc\":3}\n");
    let r = run_checks(
        &[("w".to_string(), text)],
        None,
        hydo_history::DEFAULT_BUDGET,
        None,
    )
    .unwrap();
    assert!(r.checks.iter().all(|c| c.status == Outcome::Error));
    assert!(r.verdict.unwrap().starts_with("HYDO-ORACLE: ERROR"));
}
