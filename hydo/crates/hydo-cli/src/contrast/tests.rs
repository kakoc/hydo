use super::*;

fn facts() -> Facts {
    Facts {
        services: vec!["zipline".into(), "postgres".into()],
        ..Facts::default()
    }
}

fn scheds(p: &Plan) -> Vec<(Role, &str)> {
    p.variants
        .iter()
        .map(|v| (v.role, v.schedule.as_str()))
        .collect()
}

#[test]
fn a_power_cut_is_contrasted_with_a_kill_of_every_service_and_moved() {
    let p = plan("disk=cut | run C=9", &facts()).unwrap();
    assert_eq!(p.kind, Kind::Cut);
    assert_eq!(
        scheds(&p),
        vec![
            (Role::KillAtCut, "disk=cut | run K=zipline,postgres@9+1"),
            (Role::Earlier, "disk=cut | run C=7"),
            (Role::Later, "disk=cut | run C=11"),
        ]
    );
    // the power cut after a kill (InvoiceShelf): the cut names the kind, and a second kill is
    // no schedule, so the cut only moves
    let p = plan("disk=cut dseed=0 | run K=webapp@3+4 C=20", &facts()).unwrap();
    assert_eq!(p.kind, Kind::Cut);
    assert_eq!(
        scheds(&p),
        vec![
            (Role::Earlier, "disk=cut dseed=0 | run K=webapp@3+4 C=18"),
            (Role::Later, "disk=cut dseed=0 | run K=webapp@3+4 C=22"),
        ]
    );
    // a cut at the first step cannot move earlier
    let p = plan("disk=cut | run C=2", &facts()).unwrap();
    assert_eq!(scheds(&p)[1..], [(Role::Later, "disk=cut | run C=4")]);
}

#[test]
fn a_kill_is_contrasted_with_a_graceful_stop() {
    let p = plan(
        "disk=none dseed=0 | run K=faktory@7+1 W=:p1,r300,cparallel_driver_push,0.0.0.646625532",
        &facts(),
    )
    .unwrap();
    assert_eq!(p.kind, Kind::Kill);
    assert_eq!(p.service.as_deref(), Some("faktory"));
    assert_eq!(
        p.variants[0].schedule,
        "disk=none dseed=0 | run K=faktory@7+1:term W=:p1,r300,cparallel_driver_push,0.0.0.646625532"
    );
    assert_eq!(p.variants[1].role, Role::Earlier);
    assert_eq!(p.variants[2].role, Role::Later);
}

#[test]
fn a_pause_is_contrasted_with_a_kill_and_a_shorter_pause() {
    let p = plan(
        "disk=none dseed=0 | run P=redis@5+5 W=680546dd,p4,q1,r3000",
        &facts(),
    )
    .unwrap();
    assert_eq!(p.kind, Kind::Pause);
    assert_eq!(
        scheds(&p),
        vec![
            (
                Role::KillAtPause,
                "disk=none dseed=0 | run K=redis@5+5 W=680546dd,p4,q1,r3000"
            ),
            (
                Role::Shorter,
                "disk=none dseed=0 | run P=redis@5+1 W=680546dd,p4,q1,r3000"
            ),
            (
                Role::Later,
                "disk=none dseed=0 | run P=redis@7+5 W=680546dd,p4,q1,r3000"
            ),
        ]
    );
}

#[test]
fn a_clock_step_is_contrasted_with_smaller_steps_and_the_other_way() {
    let p = plan("disk=none | run T=10:-30", &facts()).unwrap();
    assert_eq!(p.kind, Kind::Clock);
    assert_eq!(
        scheds(&p),
        vec![
            (Role::SmallerStep, "disk=none | run T=10:-3"),
            (Role::SmallestStep, "disk=none | run T=10:-1"),
            (Role::OtherWay, "disk=none | run T=10:30"),
        ]
    );
}

#[test]
fn a_network_fault_is_contrasted_with_each_direction() {
    let p = plan(
        "disk=none dseed=0 | run N=pretix-*@17-20:loss,57% W=5764a73c,p1,q2,r300",
        &facts(),
    )
    .unwrap();
    assert_eq!(p.kind, Kind::Network);
    assert_eq!(
        scheds(&p),
        vec![
            (
                Role::OneWayReq,
                "disk=none dseed=0 | run O=pretix-*@17-20:req:loss,57% W=5764a73c,p1,q2,r300"
            ),
            (
                Role::OneWayResp,
                "disk=none dseed=0 | run O=pretix-*@17-20:resp:loss,57% W=5764a73c,p1,q2,r300"
            ),
            (
                Role::Shorter,
                "disk=none dseed=0 | run N=pretix-*@17-18:loss,57% W=5764a73c,p1,q2,r300"
            ),
        ]
    );
}

#[test]
fn a_race_is_contrasted_with_the_same_commands_one_at_a_time() {
    let f = Facts {
        concurrent: true,
        ..facts()
    };
    let p = plan(
        "disk=none dseed=0 | run N=sqldb-kimai@10-11:delay,20ms,reorder,18% W=ca251a75,p3,q3,r150",
        &f,
    )
    .unwrap();
    assert_eq!(p.kind, Kind::Race);
    assert_eq!(
        scheds(&p),
        vec![
            (
                Role::Serial,
                "disk=none dseed=0 | run N=sqldb-kimai@10-11:delay,20ms,reorder,18% W=ca251a75,p1,q3,r150"
            ),
            (Role::WithoutFault, "disk=none dseed=0 | run W=ca251a75,p3,q3,r150"),
        ]
    );
    // the plan's default composition, written out with p1
    let f = Facts {
        concurrent: true,
        compose: Some((2, Some(1), 300)),
        ..facts()
    };
    let p = plan("disk=none dseed=1 | run", &f).unwrap();
    assert_eq!(
        scheds(&p),
        vec![(
            Role::Serial,
            "disk=none dseed=1 | run W=00000000,p1,q1,r300"
        )]
    );
    // a command that sends at once by itself: nothing hydo can make serial
    let f = Facts {
        concurrent: true,
        sends_at_once: true,
        compose: Some((2, Some(1), 300)),
        ..facts()
    };
    assert_eq!(plan("disk=none dseed=1 | run", &f), None);
}

#[test]
fn a_failing_disk_has_no_contrasts() {
    assert_eq!(
        plan(
            "disk=ioerr:1 dseed=910a2dec89025cc1 | run K=faktory@0+1",
            &facts()
        ),
        None
    );
    assert_eq!(plan("disk=none | run", &facts()), None);
}

#[test]
fn the_compose_plan_line_is_read() {
    let c = "x\nHYDO-COMPOSE plan W=- seed=0 p=2 q=1 r=300 n=0 rounds=20 entries=40\n";
    assert_eq!(compose_of(c), Some((2, Some(1), 300)));
    assert_eq!(compose_of("HYDO-COMPOSE plan W=ab seed=1 p=2"), None);
}

fn item(role: Role, outcome: Outcome, value: Option<i64>, shift: Option<f64>) -> Contrast {
    Contrast {
        role,
        schedule: format!("s {}", role.word()),
        value,
        outcome,
        verdict: String::new(),
        fp: Some("00".into()),
        dir: Some(format!("contrast/{}", role.word())),
        secs: 10.0,
        shift_s: shift,
    }
}

fn cs(kind: Kind, service: Option<&str>, value: Option<i64>, items: Vec<Contrast>) -> Contrasts {
    Contrasts {
        kind,
        schedule: "x".into(),
        service: service.map(str::to_string),
        value,
        netem: None,
        at_once: 3,
        budget_s: BUDGET_S,
        secs: 100.0,
        items,
    }
}

#[test]
fn a_cut_whose_kill_loses_nothing_says_the_data_was_not_synced() {
    let c = cs(
        Kind::Cut,
        None,
        Some(9),
        vec![
            item(Role::KillAtCut, Outcome::Passed, None, None),
            item(Role::Earlier, Outcome::Passed, Some(7), Some(-6.2)),
            item(Role::Later, Outcome::Same, Some(11), Some(5.0)),
        ],
    );
    let say = Say {
        sys: "Zipline",
        lost: 15,
        no_restart: false,
    };
    let w = words(&c, &say);
    assert!(w.replaces_guess);
    assert_eq!(
        w.cause,
        vec![
            "A kill of every service at the same step loses nothing, so what the power cut took \
              was still in memory and not yet on the disk. Zipline does not sync them (fsync) \
              before it answers."
        ]
    );
    assert_eq!(
        w.window.as_deref(),
        Some("A power cut 6 s earlier loses nothing, and one 5 s later loses confirmed data too.")
    );
    // the round trip of the file
    assert_eq!(Contrasts::of_json(&c.to_json()), Some(c));
}

#[test]
fn a_kill_whose_graceful_stop_loses_nothing_says_the_service_keeps_it_in_memory() {
    let c = cs(
        Kind::Kill,
        Some("redis"),
        Some(3),
        vec![item(Role::Graceful, Outcome::Passed, None, None)],
    );
    let say = Say {
        sys: "OpnForm",
        lost: 12,
        no_restart: false,
    };
    assert_eq!(
        words(&c, &say).cause,
        vec![
            "A graceful stop of `redis` (SIGTERM) at the same step loses nothing, so `redis` \
              keeps them in memory and writes them to the disk only when it stops: a crash loses them. \
              OpnForm confirmed them before they were kept for good."
        ]
    );
}

#[test]
fn a_race_that_passes_one_at_a_time_is_a_race() {
    let c = cs(
        Kind::Race,
        None,
        None,
        vec![
            item(Role::Serial, Outcome::Passed, None, None),
            item(Role::WithoutFault, Outcome::Same, None, None),
        ],
    );
    let say = Say {
        sys: "Kimai",
        lost: 0,
        no_restart: false,
    };
    let w = words(&c, &say);
    assert!(w.replaces_guess);
    assert!(w.cause[0]
        .starts_with("The same commands run one at a time pass your check, so this is a race"));
    assert_eq!(
        w.window.as_deref(),
        Some("Without the network fault it fails the same way too: the race needs no fault.")
    );
    // a serial run whose requests still overlapped says nothing
    let c = cs(
        Kind::Race,
        None,
        None,
        vec![item(Role::Serial, Outcome::NotSerial, None, None)],
    );
    assert_eq!(words(&c, &say), Words::default());
}

#[test]
fn a_clock_step_says_the_direction_and_the_smaller_steps() {
    let c = cs(
        Kind::Clock,
        None,
        Some(-30),
        vec![
            item(Role::SmallerStep, Outcome::Same, Some(-3), None),
            item(Role::SmallestStep, Outcome::Passed, Some(-1), None),
            item(Role::OtherWay, Outcome::Passed, Some(30), None),
        ],
    );
    let say = Say {
        sys: "PhotoPrism",
        lost: 0,
        no_restart: false,
    };
    let w = words(&c, &say);
    assert!(!w.replaces_guess);
    assert_eq!(
        w.cause,
        vec!["A step forward of 30 s passes your check, so it is the clock going back that breaks it."]
    );
    assert_eq!(
        w.window.as_deref(),
        Some("A step back of 3 s fails the same way, and a step back of 1 s passes your check.")
    );
}

#[test]
fn a_pause_and_a_network_fault_say_what_their_contrasts_show() {
    let say = Say {
        sys: "Svix",
        lost: 4,
        no_restart: false,
    };
    let c = cs(
        Kind::Pause,
        Some("redis"),
        Some(5),
        vec![
            item(Role::KillAtPause, Outcome::Same, None, None),
            item(Role::Shorter, Outcome::Passed, Some(1), None),
        ],
    );
    let w = words(&c, &say);
    assert_eq!(
        w.cause,
        vec![
            "With `redis` killed at the same step instead of paused, it loses confirmed data too. Svix \
              also loses the work when `redis` is down."
        ]
    );
    assert_eq!(
        w.window.as_deref(),
        Some("A pause of one step loses nothing.")
    );
    let c = cs(
        Kind::Network,
        Some("pretix-*"),
        Some(17),
        vec![
            item(Role::OneWayReq, Outcome::Passed, None, None),
            item(Role::OneWayResp, Outcome::Same, None, None),
        ],
    );
    let say = Say {
        sys: "Pretix",
        lost: 0,
        no_restart: false,
    };
    assert_eq!(
        words(&c, &say).cause,
        vec![
            "With the fault only on the packets that `pretix` sends it passes your check, and \
              with the fault only on the packets that `pretix` receives it fails the same way."
        ]
    );
}

#[test]
fn the_flags_are_taken() {
    let mut a: Vec<String> = ["x", "--contrast", "--contrast-budget", "60"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(take_flags(&mut a), Ok(Some(60)));
    assert_eq!(a, vec!["x".to_string()]);
    let mut a = vec!["--contrast-budget".to_string(), "60".to_string()];
    assert!(take_flags(&mut a).is_err());
    let mut a = vec!["x".to_string()];
    assert_eq!(take_flags(&mut a), Ok(None));
}

#[test]
fn moves_that_end_alike_without_times_are_one_phrase() {
    let c = cs(
        Kind::Cut,
        None,
        Some(9),
        vec![
            item(Role::KillAtCut, Outcome::Passed, None, None),
            item(Role::Earlier, Outcome::Same, Some(7), None),
            item(Role::Later, Outcome::Same, Some(11), None),
        ],
    );
    let say = Say {
        sys: "Zipline",
        lost: 15,
        no_restart: false,
    };
    assert_eq!(
        words(&c, &say).window.as_deref(),
        Some("A power cut 2 workload steps earlier or later loses confirmed data too.")
    );
}

#[test]
fn the_same_check_finding_another_thing_fails_another_way() {
    assert_eq!(
        found_key("m5 was acknowledged to process 5 at 218.535 s and never delivered"),
        found_key("m10 was acknowledged to process 10 at 234.689 s and never delivered")
    );
    assert_ne!(
        found_key("ppc: check pairs: GET album atq7s0ji5bxt2g3e <nil> 404"),
        found_key("ppc: check pairs: 29 of 60 acknowledged edits are lost")
    );
}

#[test]
fn contrasts_that_all_fail_another_way_alike_say_so() {
    let mut a = item(Role::SmallerStep, Outcome::Other, Some(-3), None);
    a.verdict =
        "HYDO-ORACLE: VIOLATION [pairs] ppc: check pairs: 29 of 60 acknowledged edits are lost"
            .into();
    let mut b = item(Role::OtherWay, Outcome::Other, Some(30), None);
    b.verdict =
        "HYDO-ORACLE: VIOLATION [pairs] ppc: check pairs: 26 of 60 acknowledged edits are lost"
            .into();
    let c = cs(Kind::Clock, None, Some(-30), vec![a, b]);
    let say = Say {
        sys: "PhotoPrism",
        lost: 0,
        no_restart: false,
    };
    let w = words(&c, &say);
    assert_eq!(w.cause.len(), 1, "{w:?}");
    assert!(
        w.cause[0].starts_with("Each change hydo tried made your check fail another way (`"),
        "{w:?}"
    );
    assert!(w.cause[0].contains("acknowledged edits are lost"), "{w:?}");
}

#[test]
fn a_network_fault_that_fails_on_either_direction_says_it_once() {
    let c = cs(
        Kind::Network,
        Some("pretix-*"),
        Some(17),
        vec![
            item(Role::OneWayReq, Outcome::Same, None, None),
            item(Role::OneWayResp, Outcome::Same, None, None),
            item(Role::Shorter, Outcome::Passed, Some(1), None),
        ],
    );
    let say = Say {
        sys: "Pretix",
        lost: 0,
        no_restart: false,
    };
    let w = words(&c, &say);
    assert_eq!(
        w.cause,
        vec!["With the fault on either direction alone it fails the same way."]
    );
    assert_eq!(
        w.window.as_deref(),
        Some("The same network fault for one step passes your check.")
    );
}
