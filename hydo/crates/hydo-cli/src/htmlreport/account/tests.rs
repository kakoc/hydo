use super::*;

#[test]
fn history_records_give_ids_and_times() {
    let mut recs = Vec::new();
    records_of(
        "HYDO-HIST drive 0 ok 80190000000 send r0 r0-0;o=5G23H4.png\n\
         hydo-ob: KILLED redis before step 3\n\
         HYDO-FAULT pause redis boot=1 step=5 up_before_ms=213276\n",
        false,
        &mut recs,
    );
    assert_eq!(
        recs[0],
        Rec::Op {
            ty: "ok".into(),
            secs: 80.19,
            op: "send".into(),
            ids: vec!["r0-0".into()],
            sys: vec![Some("5G23H4.png".into())],
            gone: vec![],
        }
    );
    match &recs[1] {
        Rec::Fault {
            kind,
            service,
            secs,
            ..
        } => {
            assert_eq!(*kind, FaultKind::Kill);
            assert_eq!(service.as_deref(), Some("redis"));
            assert_eq!(*secs, Some(213.276));
        }
        r => panic!("{r:?}"),
    }
}

#[test]
fn witnesses_are_known_ids_the_words_name() {
    let recs = vec![
        Rec::Acked(vec!["d0.1".into(), "d0.2".into(), "d1.1".into()]),
        Rec::Op {
            ty: "ok".into(),
            secs: 1.0,
            op: "send".into(),
            ids: vec!["m5".into()],
            sys: vec![Some("msg_1".into())],
            gone: vec![],
        },
    ];
    assert_eq!(
        witnesses(
            "never stored: d0.1, d0.2. msg_1 was acknowledged; m55",
            &recs,
            false
        ),
        vec!["d0.1", "d0.2", "m5"]
    );
}

#[test]
fn a_claim_keeps_its_first_witnesses() {
    let s = "15 of 15 judged operations did not end as the system answered them: a; b; c; d; e; and 10 more";
    assert_eq!(
        claim_head(s, 2),
        "15 of 15 judged operations did not end as the system answered them: a; b; and 13 more"
    );
}

#[test]
fn ids_confirmed_during_a_pause_are_named_so() {
    let mut recs = Vec::new();
    records_of(
        "HYDO-HIST h 4 ok 210265015000 send hooks m4;o=x4\n\
         hydo-ob: PAUSED redis before step 5\n\
         HYDO-FAULT pause redis boot=1 step=5 up_before_ms=213276\n\
         HYDO-HIST h 5 ok 218535015000 send hooks m5;o=m5\n\
         hydo-ob: RESUMED redis before step 10\n\
         HYDO-HIST h 9 ok 228554424718 send hooks m9;o=x9\n",
        false,
        &mut recs,
    );
    let pr = Project {
        system: "Svix".into(),
        ..Project::default()
    };
    let w = when_words(&recs, &["m5".to_string()], &pr).unwrap();
    assert!(
        w.starts_with("`m5` was confirmed while `redis` was paused."),
        "{w}"
    );
    assert!(w.contains("none of the other 2 requests"), "{w}");
}

#[test]
fn seconds_in_words() {
    assert_eq!(secs_words(0.04), "0 s");
    assert_eq!(secs_words(3.0), "3 s");
    assert_eq!(secs_words(2.96), "3 s");
    assert_eq!(secs_words(0.25), "0.3 s");
}

fn fixture(name: &str) -> (std::path::PathBuf, Run) {
    let d = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/account")
        .join(name);
    let run: Run =
        serde_json::from_str(&std::fs::read_to_string(d.join("result.json")).unwrap()).unwrap();
    (d, run)
}

/// Svix's message confirmed while Redis was paused and never delivered (Milestone 567's
/// measurement run, campaign Y's finding). The fixture has no project folder, so the system is
/// "your system".
#[test]
fn the_account_of_a_message_lost_during_a_pause() {
    let (d, run) = fixture("pause");
    let a = of_run(&d, &run, "hydo-out/pause").unwrap();
    let t = text(&a);
    assert!(t.contains("What your app promised:"), "{t}");
    assert!(
        a.did[0].starts_with("`redis` was paused, 3 s after your system confirmed `m4`"),
        "{:?}",
        a.did
    );
    assert_eq!(a.did[1], "`redis` continued 15 s later.", "{:?}", a.did);
    let has = |s: &str| a.instead.iter().any(|x| x.contains(s));
    assert!(
        has("4 messages that your system confirmed and that never arrived: `m5`, `m6`, `m7` and `m8`."),
        "{:?}",
        a.instead
    );
    assert!(
        has("All 4 were confirmed while `redis` was paused."),
        "{:?}",
        a.instead
    );
    assert!(
        a.instead_quotes[0].starts_with("svc: undelivered m5"),
        "{:?}",
        a.instead_quotes
    );
    assert!(a.cause[0].contains("did not respond"), "{:?}", a.cause);
    assert_eq!(a.cause_quotes[0].0, "postgres");
    assert!(
        a.cause
            .iter()
            .any(|c| c.contains("first while `redis` was paused")),
        "{:?}",
        a.cause
    );
    assert!(a.again.contains("P=redis@5+5"), "{}", a.again);
    assert!(a.sure.contains("once"), "{}", a.sure);
    assert!(!a.sure.contains(&run.fingerprints.fp), "{}", a.sure);
    // the same run gives the same account
    assert_eq!(of_run(&d, &run, "hydo-out/pause").unwrap(), a);
    // and a page card with every part
    let h = html(&a);
    for l in LABELS {
        assert!(h.contains(l), "{l}");
    }
}

/// Zipline's uploads lost at a power cut: the read-back's ids, and the time they took.
#[test]
fn the_account_of_uploads_lost_at_a_power_cut() {
    let (d, run) = fixture("cut");
    let a = of_run(&d, &run, "hydo-out/cut").unwrap();
    assert!(
        a.did[0].starts_with("The power was cut, right after your system confirmed `r0-14`"),
        "{:?}",
        a.did
    );
    let has = |s: &str| a.instead.iter().any(|x| x.contains(s));
    assert!(
        has(
            "read back the 15 writes that your system had confirmed, and none of them is \
             there: `r0-0` (`5G23H4.png`)"
        ),
        "{:?}",
        a.instead
    );
    assert!(
        has("your system confirmed all 15 in the 3 s before the power cut."),
        "{:?}",
        a.instead
    );
    assert!(a.cause[0].contains("fsync"), "{:?}", a.cause);
}

#[test]
fn a_fault_loses_its_step_when_the_app_says_when() {
    assert_eq!(
        without_step("`redis` was paused after 5 steps"),
        "`redis` was paused"
    );
    assert_eq!(
        without_step("The power was cut after 9 steps"),
        "The power was cut"
    );
    assert_eq!(
        steps_words("hydo started `redis` again after 4 steps", true),
        "hydo started `redis` again after 4 test commands"
    );
}

#[test]
fn an_error_line_is_placed_in_its_fault_window() {
    let mut recs = Vec::new();
    records_of(
        "hydo-ob: PAUSED redis before step 5\nhydo-ob: RESUMED redis before step 10\n",
        false,
        &mut recs,
    );
    assert_eq!(window_of(&recs, 3).as_deref(), Some("before the faults"));
    assert_eq!(
        window_of(&recs, 5).as_deref(),
        Some("while `redis` was paused")
    );
    assert_eq!(window_of(&recs, 12), None);
}

#[test]
fn contrast_runs_take_the_place_of_the_guess_and_are_listed() {
    use crate::contrast::{Contrast, Contrasts, Kind, Outcome, Role};
    let (d, run) = fixture("cut");
    let item = |role, schedule: &str, outcome, value, shift_s| Contrast {
        role,
        schedule: schedule.into(),
        value,
        outcome,
        verdict: String::new(),
        fp: None,
        dir: None,
        secs: 60.0,
        shift_s,
    };
    let cs = Contrasts {
        kind: Kind::Cut,
        schedule: run.schedule.clone(),
        service: None,
        value: Some(9),
        netem: None,
        at_once: 3,
        budget_s: 1800,
        secs: 120.0,
        items: vec![
            item(
                Role::KillAtCut,
                "disk=cut | run K=zipline,postgres@9+1",
                Outcome::Passed,
                None,
                None,
            ),
            item(
                Role::Earlier,
                "disk=cut | run C=7",
                Outcome::Passed,
                Some(7),
                Some(-6.0),
            ),
            item(
                Role::Later,
                "disk=cut | run C=11",
                Outcome::Same,
                Some(11),
                Some(5.0),
            ),
        ],
    };
    let a = build(
        &d,
        &run,
        "hydo-out/cut",
        Context {
            contrasts: Some(cs),
            again: Some("hydo run \"disk=cut | run C=9\"".into()),
            ..Context::default()
        },
    )
    .unwrap();
    assert!(
        a.cause[0].starts_with("A kill of every service at the same step loses nothing"),
        "{:?}",
        a.cause
    );
    assert_eq!(
        a.cause[1],
        "A power cut 6 s earlier loses nothing, and one 5 s later loses confirmed data too."
    );
    // the guess about the disk is gone: the contrast measured it
    assert!(
        !a.cause
            .iter()
            .any(|c| c.contains("before their data reached")),
        "{:?}",
        a.cause
    );
    assert_eq!(
        a.contrasts[0],
        (
            "A kill of every service in place of the power cut: passes.".to_string(),
            "hydo run \"disk=cut | run K=zipline,postgres@9+1\"".to_string()
        )
    );
    assert!(
        text(&a).contains(&format!(
            "{CONTRASTS}:\n   A kill of every service in place of the power cut: passes.\n     hydo run"
        )),
        "{}",
        text(&a)
    );
}
