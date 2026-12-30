//! The schedule language by example: what is accepted (and prints back byte for byte), what the
//! host side normalises, what is refused, and the hand-written schedules of the documentation.
//! These examples, with the explorer corpus (hydo-explore's tests/corpus.rs), are the language's specification.

use hydo_schedule::*;
use std::path::Path;

fn round_trip(s: &str) {
    let p = Schedule::parse(s).unwrap_or_else(|e| panic!("refused {s:?}: {e}"));
    assert_eq!(p.to_string(), s, "printed differently");
    assert_eq!(Schedule::parse(&p.to_string()).unwrap(), p);
}

fn refused(s: &str, why: &str) {
    match Schedule::parse(s) {
        Ok(p) => panic!("accepted {s:?} (printed {p}); expected a refusal containing {why:?}"),
        Err(e) => assert!(
            e.message.contains(why),
            "{s:?}: message {:?} does not contain {why:?}",
            e.message
        ),
    }
}

/// The state search's branch points (docs/design/state-search.md): `br=<clock>` and the timing
/// that follows it; the run's own tokens are the ones before the first `br=`.
#[test]
fn branch_points() {
    let t =
        "disk=none dseed=1 pct=5 pctn=3 pctk=100 br=900 tj=7 tjpm=100 br=1200 | run K=redis@5+2";
    round_trip(t);
    let s = Schedule::parse(t).unwrap();
    assert!(matches!(s.host_token("pct"), Some(HostToken::Pct(5))));
    assert!(s.host_token("tj").is_none());
    let bp = s.branch_points();
    assert_eq!(bp.len(), 2);
    assert_eq!(bp[0].0, 900);
    assert_eq!(bp[0].1.len(), 2);
    assert!(bp[1].1.is_empty());
    assert_eq!(
        s.without_branch_points().to_string(),
        "disk=none dseed=1 pct=5 pctn=3 pctk=100 | run K=redis@5+2"
    );
    // a second pct= after br= is the branch point's, not a repeated token
    round_trip("disk=none pct=5 pctn=3 br=900 pct=6 pctn=3 | run");
    refused("disk=none br=900 dseed=1 | run", "after br=");
    refused("disk=none br=900 br=800 | run", "go up");
    refused("disk=none br=900 pctn=3 | run", "without pct=");
    refused("disk=none br=900 pct=1 pct=2 | run", "twice");
}

/// The committed sample: about 1,700 strings from the explorer corpus, chosen so that every token
/// kind and every rule appears (picked from corpus.py's output before M107, by pattern, then every 900th line).
#[test]
fn sample_round_trips() {
    let text = include_str!("sample.txt");
    let mut n = 0;
    for line in text.lines() {
        round_trip(line);
        n += 1;
    }
    assert!(n > 1000, "{n}");
}

#[test]
fn hand_written_forms() {
    for s in [
        "disk=none | run",
        "disk=cut | run C=12",
        "disk=cut | run C=12 R=everysec",
        "disk=cut | run C=12 S=never",
        "disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=24",
        "disk=none dseed=1 | run K=etcd1@10+1 P=etcd3@26+1",
        "disk=none dseed=890abaea1c4d92d3 | run K=etcd1@10+1 P=etcd3@26+1 T=2:-30",
        "disk=none dseed=e80bd3fbb759c1c1 | run K=redis@3+3 N=kafka@21-25:delay,20ms,reorder,11% P=kafka@16+1 T=21:15768000 Q=2d",
        "disk=none dseed=1 | run N=primary-replica@5-10:loss,100%",
        "disk=none dseed=1 | run N=a-*@5-10:loss,100%",
        "disk=none | run O=redis@5-10:resp:loss,100%",
        "disk=none | run F=app<mysql@9#15:orders:150000",
        "disk=none | run F=redis<workload@3#2:500",
        "disk=none | run F=redis>kafka@3:500",
        "disk=none | run F=a>b@4#0:1000",
        "disk=none | run H=orders.place@10-13:drop",
        "disk=none dseed=fbb60485ae17b0ba | run H=payments.charge@6-9:reset,p=50",
        "disk=none | run H=orders@0-30:status=UNAVAILABLE,effect=yes,rpc=Place,call=3-5",
        "disk=none | run H=orders@0-30:reset=conn,cut=2,dir=req,p=25,seed=417",
        "disk=none | run H=pay.hook@2-4:dup,reorder,late=5000,lost",
        "disk=none | run H=pay@2-4:status=503,retry-after=2,effect=no",
        "disk=none | run K=nkv@8+2 B=5abc",
        "disk=none | run B=5abc,1000,300",
        "disk=none dseed=1 | run W=0000002a,p4,q2,r100",
        "disk=none dseed=1d0b14e4db018fed | run W=fc94c8ea,p2,q2,r200,n2,x4,o0.4.6",
        "disk=ioerr:3 dseed=281cc34161f446f4 | run K=redis@1+1 W=6311ab23,p1,q2,r100,n6,x2-3,o0.6",
        "disk=none | run W=86f364de,p1,q1,r50,n7,x0.3-4,oanytime_read+parallel_driver_set",
        "disk=none dseed=aac8c00000a81e44 | run W=:p2,r100,cparallel_driver_transfer,2.1.0.605251887,3.1.0.644948928,21.10.0.1819369132",
        "disk=cut dseed=1 | run C=10 R=no W=:p1,r50,t300,cparallel_driver_set,1.1.0.733611656",
        "disk=none | run W=@77a712ab06ef",
        "disk=none | run W=-",
        "disk=none | run X=front@3~80 Q=4",
        "disk=cut dseed=0 cf=204 | run",
        "disk=cut dseed=0 cfn | run",
        "disk=cut dseed=0 q=50000 | run K=kafka@5+2 C=20",
        "disk=none dseed=0 tj=25ff9e5a67bfdc67 tjpm=200 tjmax=16383 pp=16384 | run S=32efe18d",
        "disk=none dseed=0 tj=7 tjpm=100 tjmax=500000 tjlo=12 tjhi=0 rb=16 | run",
        "disk=none dseed=0 tjx=3:100,9:2000 | run",
        "disk=none dseed=0 pp=65536 pptsc=4000000 | run",
        "disk=none dseed=0 xt=1f xtr=4 xtpm=500 xtlo=1 xthi=9 xtsc=7 | run",
        "disk=none dseed=0 xtx=100,2000,30000 | run",
        "disk=none dseed=0 q=100 qs=3f qb=2000:20:250 qbs=9 qm=160 | run",
        "disk=none dseed=0 pct=abc pctn=10 pctk=3000 spin=rewind | run",
        "disk=none loop=7fe790bab39c | run",
        "disk=none loop=5649cd82185d,7f271d02214d | run C=4",
        "disk=lying:12 dseed=ea0cf4c47365be7a | run C=5",
        "| run",
    ] {
        round_trip(s);
    }
}

/// Milestone 514 (tentative number): `loop=` takes up to 32 hex addresses (16 before Milestone
/// 517), never 0, and keeps one copy of an address given twice.
#[test]
fn loop_addresses() {
    let s = Schedule::parse("disk=none loop=0x10,20,10 | run").unwrap();
    assert_eq!(
        s.host_token("loop"),
        Some(&HostToken::Loop(vec![0x10, 0x20]))
    );
    assert_eq!(s.to_string(), "disk=none loop=10,20 | run");
    let many: Vec<String> = (1..=33).map(|a| format!("{a:x}")).collect();
    refused(
        &format!("disk=none loop={} | run", many.join(",")),
        "at most 32",
    );
    refused("disk=none loop=0 | run", "not 0");
    refused("disk=none loop=xyz | run", "not a hex number");
}

#[test]
fn types() {
    let s = Schedule::parse(
        "disk=cut dseed=1f | run K=redis@3+2 C=12 R=everysec W=:p2,r100,cparallel_driver_x,0.1.0.5",
    )
    .unwrap();
    assert_eq!(s.disk(), Disk::Cut);
    assert_eq!(s.dseed(), 0x1f);
    assert!(s.has_power_cut());
    assert_eq!(s.host_text(), "disk=cut dseed=1f");
    assert_eq!(
        s.guest_text(),
        "run K=redis@3+2 C=12 R=everysec W=:p2,r100,cparallel_driver_x,0.1.0.5"
    );
    assert_eq!(
        s.guest[0],
        GuestToken::Kill {
            target: Target::Service("redis".into()),
            at: 3,
            down: 2,
            term: false
        }
    );
    assert_eq!(
        s.guest[2],
        GuestToken::Knob {
            letter: 'R',
            value: "everysec".into()
        }
    );
    match &s.guest[3] {
        GuestToken::Compose(Compose::Resolved(f)) => {
            assert_eq!(
                f[2],
                ResolvedField::Commands(vec!["parallel_driver_x".into()])
            );
            assert_eq!(
                f[3],
                ResolvedField::Entry {
                    entry: 0,
                    round: 1,
                    command: 0,
                    seed: 5
                }
            );
        }
        t => panic!("{t:?}"),
    }
    let c = Schedule::parse("disk=cut cf=3 | run").unwrap();
    assert!(c.has_power_cut());
    assert!(!Schedule::parse("disk=cut | run K=a@1+1")
        .unwrap()
        .has_power_cut());
    assert_eq!(Schedule::parse("| run").unwrap().disk(), Disk::None);
    let n = Schedule::parse("disk=none | run N=kafka@21-25:delay,20ms,reorder,11%").unwrap();
    assert_eq!(
        n.guest[0],
        GuestToken::Net {
            target: NetTarget::Service("kafka".into()),
            from: 21,
            to: 25,
            netem: vec![Netem::Delay(20), Netem::Reorder(11)]
        }
    );
}

/// Milestone 559 (tentative number): lockstep slots, `slot,<ms>ms`, in `N=` and `O=`
/// (docs/design/race-finder.md). They print back byte for byte, a slot of 0 ms or without its
/// unit is refused, and the plain words say what they do without calling them a fault.
#[test]
fn lockstep_slots() {
    let t = "disk=none | run N=kimai@0-20:slot,20ms O=sqldb@0-20:req:slot,5ms";
    let s = Schedule::parse(t).unwrap();
    assert_eq!(s.to_string(), t);
    assert_eq!(
        s.guest[0],
        GuestToken::Net {
            target: NetTarget::Service("kimai".into()),
            from: 0,
            to: 20,
            netem: vec![Netem::Slot(20)]
        }
    );
    for bad in [
        "disk=none | run N=a@0-2:slot,0ms",
        "disk=none | run N=a@0-2:slot,20",
        "disk=none | run N=a@0-2:slot,20%",
    ] {
        assert!(Schedule::parse(bad).is_err(), "{bad}");
    }
    let both = Schedule::parse("disk=none | run N=a@1-3:slot,10ms,delay,5ms").unwrap();
    assert_eq!(both.guest[0].to_string(), "N=a@1-3:slot,10ms,delay,5ms");
    assert!(hydo_schedule::describe::slots_only(&[Netem::Slot(5)]));
    assert!(!hydo_schedule::describe::slots_only(&[
        Netem::Slot(5),
        Netem::Delay(5)
    ]));
    assert!(!hydo_schedule::describe::slots_only(&[]));
}

/// The host part never reaches the guest, so a loose spelling is accepted and printed canonically
/// (the run is the same: the engines read the same numbers).
#[test]
fn host_side_normalises() {
    for (inp, out) in [
        ("disk=none  dseed=0x1F | run", "disk=none dseed=1f | run"),
        (
            "  dseed=001 disk=cut | run C=3",
            "dseed=1 disk=cut | run C=3",
        ),
        ("disk=ioerr:03 | run", "disk=ioerr:3 | run"),
        (
            "disk=none tj=00AB tjpm=010 tjmax=5 | run",
            "disk=none tj=ab tjpm=10 tjmax=5 | run",
        ),
        ("disk=none| run", "disk=none | run"),
        ("disk=none | run C=3  \n", "disk=none | run C=3"),
    ] {
        let p = Schedule::parse(inp).unwrap_or_else(|e| panic!("{inp:?}: {e}"));
        assert_eq!(p.to_string(), out, "{inp:?}");
        assert!(!Schedule::is_canonical(inp) || inp == out);
        assert!(Schedule::is_canonical(out));
    }
}

/// Refusals. Each says which side refuses the same string: "C" = hvx_explore.c parse_sched
/// ("bad schedule"), "py" = explore.py parse / FC_RE / H_RE (an exception), "guest" = the init
/// (a HYDO-ORACLE ERROR), "world" = hydo-world refuses the rule, "Rust" = refused only here
/// (stricter than the engines, which ignore or misread it).
#[test]
fn refusals() {
    // C: no '|'
    refused("disk=none run", "needs a '|'");
    // C: a disk value other than none, cut, ioerr:P, lying:P returns -1
    refused("disk=bogus | run", "the disk is none");
    refused("disk=lying | run", "the disk is none");
    // Rust (C: atoi("") = 0 is accepted as probability 0)
    refused("disk=ioerr: | run", "disk=ioerr:");
    refused("disk=lying:x | run", "disk=lying:");
    // C: cf=0, cf= without disk=cut (no disk= means none), cf= with a guest C=
    refused("disk=cut cf=0 | run", "cf=0");
    refused("disk=none cf=3 | run", "cf= needs disk=cut");
    refused("cf=3 | run", "cf= needs disk=cut");
    refused("disk=cut cf=3 | run C=5", "two power cuts");
    // C parse_turns: q=0, qs=0, malformed qb=, qb= with B or s 0 or permille > 1000, qbs= without qb=, qm= < 8
    refused("disk=none q=0 | run", "q=0");
    refused("disk=none qs=0 | run", "qs=0");
    refused("disk=none qb=5:2 | run", "expected <B>:<s>:<permille>");
    refused("disk=none qb=5:0:10 | run", "at least 1");
    refused("disk=none qb=5:2:1001 | run", "at most 1000");
    refused("disk=none qbs=3 | run", "needs qb=");
    refused("disk=none qm=7 | run", "at least 8");
    // C parse_tj / parse_preempt: more than 32 entries, an entry without ':' or not a number
    let many = (0..33)
        .map(|i| format!("{i}:1"))
        .collect::<Vec<_>>()
        .join(",");
    refused(&format!("disk=none tjx={many} | run"), "at most 32");
    refused("disk=none tjx=5 | run", "<tick>:<delay>");
    let many = (0..33).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    refused(&format!("disk=none xtx={many} | run"), "at most 32");
    refused("disk=none xtx=a | run", "xtx= entry");
    // Rust: the C ignores these (an unknown word, a second copy, a modifier alone, both forms)
    refused("disk=none dsed=1 | run", "unknown host token");
    refused("disk=none disk=cut | run", "appears twice");
    refused("disk=none tjpm=5 | run", "without tj=");
    refused("disk=none tjlo=5 | run", "without tj=");
    refused("disk=none xtr=5 | run", "without xt=");
    refused("disk=none pctn=5 | run", "without pct=");
    refused("disk=none tj=1 tjx=1:2 | run", "together");
    refused("disk=none xt=1 xtx=1 | run", "together");
    refused("disk=none dseed=12zz | run", "not a hex number");
    refused("disk=none spin=always | run", "rewind");
    // Rust: the guest part is typed and logged as written, so its spacing is part of the run
    refused("disk=none |run", "one space after '|'");
    refused("disk=none |  run", "starts with \"run\"");
    refused("disk=none | run  C=3", "exactly one space");
    // Rust (the init only acts on a "run" command)
    refused("disk=none | go", "starts with \"run\"");
    refused("disk=none | runK=a@1+1", "starts with \"run\"");
    // py: explore.py parse splits every guest token at '=' (ValueError without one)
    refused("disk=none | run K", "expected <LETTER>=<value>");
    // Rust: the init reads only single upper-case letters and ignores the rest
    refused("disk=none | run k=1", "one upper-case letter");
    refused("disk=none | run KK=1", "one upper-case letter");
    refused("disk=none | run S=", "needs a value");
    // Rust: non-canonical guest numbers (the guest logs them as written; the shell would read
    // 05 as octal in $((..)))
    refused("disk=none | run K=redis@05+1", "leading zero");
    refused("disk=none | run C=+3", "not a decimal");
    refused("disk=none | run T=3:-0", "not -0");
    refused("disk=none | run B=0abc", "leading zero");
    refused("disk=none | run B=ABC", "lower-case hex");
    refused("disk=none | run K=Redis@1+1", "service name");
    refused("disk=none | run K=redis@1", "<svc>@<at>+<n>");
    refused("disk=none | run P=redis@1~5", "<svc>@<at>~<off>:<dur>");
    refused("disk=none | run X=front@1+5", "<svc>@<at>~<ms>");
    refused("disk=none | run Q=2x", "not a decimal");
    // Rust (explore.py's parse reads netem values with \D removed and tc gets the rest)
    refused("disk=none | run N=redis@1-2:loss", "in pairs");
    refused("disk=none | run N=redis@1-2:rate,1mbit", "netem kind");
    refused("disk=none | run N=redis@1-2:delay,1s", "<n>ms");
    refused("disk=none | run N=redis@1-2:loss,5", "percentage");
    // guest: hydo-init.sh die_oracle "bad one-way direction"
    refused("disk=none | run O=redis@1-2:both:loss,5%", "req or resp");
    // py: FC_RE (and the guest's fc_parse: no @, no > or <, no :<dur>, step/n/dur not numbers)
    refused("disk=none | run F=redis@3:500", "no > or <");
    refused("disk=none | run F=redis>kafka:500", "no @");
    refused("disk=none | run F=redis>kafka@3", "no :<dur>");
    refused("disk=none | run F=redis>kafka@x#1:500", "not a decimal");
    refused("disk=none | run F=Redis>kafka@3:500", "service name");
    // Rust: FC_RE takes an empty match, which explore.py then drops when it prints
    refused("disk=none | run F=redis>kafka@3#1::500", "match string");
    // py: H_RE (target lower case with at most one '.', a window, ':' and rules)
    refused("disk=none | run H=Pay@1-2:drop", "the target is");
    refused("disk=none | run H=a.b.c@1-2:drop", "the target is");
    refused("disk=none | run H=pay@1:drop", "the window is");
    refused("disk=none | run H=pay@1-2", "no :<rules>");
    refused("disk=none | run H=pay@1-2:", "no rules");
    // world: hydo-world refuses an unknown rule and these values when the fault is switched on
    refused("disk=none | run H=pay@1-2:explode", "unknown rule");
    refused("disk=none | run H=pay@1-2:effect=maybe", "effect=yes");
    refused("disk=none | run H=pay@1-2:reset=all", "reset=stream");
    refused("disk=none | run H=pay@1-2:dir=up", "dir=req");
    refused("disk=none | run H=pay@1-2:call=0", "counted from 1");
    refused("disk=none | run H=pay@1-2:call=5-3", "1 <= a <= b");
    refused("disk=none | run H=pay@1-2:delay=x", "not a decimal");
    // Rust: hydo-world accepts an empty rule (a stray ','), a value on drop and a lower-case name
    refused("disk=none | run H=pay@1-2:drop,", "unknown rule");
    refused("disk=none | run H=pay@1-2:drop=1", "takes no value");
    refused(
        "disk=none | run H=pay@1-2:status=unavailable",
        "upper-case gRPC status",
    );
    // py (hydo_composer.parse_w / parse_resolved) and Rust (the seed's spelling)
    refused("disk=none | run W=2a,p1", "8 lower-case hex digits");
    refused("disk=none | run W=0000002a,p1,z3", "unknown field");
    refused("disk=none | run W=0000002a,p1,", "unknown field");
    refused("disk=none | run W=0000002a,obogus_x", "command id");
    refused(
        "disk=none | run W=:r100,cparallel_driver_x,0.0.0.1",
        "has p, r and at least one entry",
    );
    refused(
        "disk=none | run W=:p1,r100,cparallel_driver_x",
        "has p, r and at least one entry",
    );
    refused(
        "disk=none | run W=:p1,r100,0.0.0.1,cparallel_driver_x",
        "of a table of 0",
    );
    refused(
        "disk=none | run W=:p1,r100,cparallel_driver_x,0.0.1.1",
        "of a table of 1",
    );
    refused(
        "disk=none | run W=:p1,r100,cparallel_driver_x,0.1.0.1,0.2.0.1",
        "unique",
    );
    refused(
        "disk=none | run W=:p1,r100,cparallel_driver_x,0.2.0.1,1.1.0.1",
        "rounds never go back",
    );
    refused(
        "disk=none | run W=:p1,r100,cnot_a_kind,0.0.0.1",
        "command id",
    );
    refused("disk=none | run W=@abc", "12 lower-case hex");
    // Rust: hvx_explore keeps 511 bytes of the guest part and would cut a longer one short
    let long = format!("disk=none | run {}", vec!["C=1"; 130].join(" "));
    refused(&long, "keeps 511");
}

/// M139: the reaction token `A=<event>[@<step>][+<ms>]:<action>`.
#[test]
fn reactions() {
    for s in [
        "disk=cut dseed=0 | run P=kafka@5+2 A=client.place_failed:cut",
        "disk=none dseed=0 | run O=kafka@5-10:resp:loss,100% A=client.outcome_unknown+20:kill-front",
        "disk=none dseed=0 | run P=kafka@5+25 A=client.outcome_unknown@5+500:cont-kafka",
        "disk=none dseed=0 | run A=server.store_error@3:stop-mysql-3000 A=client.place_failed:cut",
        "disk=none | run A=Fault-X.y_1:kill-redis",
        "disk=none | run A=meili.swap_acked#3@20+14:kill-now-meilisearch",
        "disk=none | run A=meili.swap_acked#2:cut",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run A=client.place_failed@4+250:stop-kafka-1000").unwrap();
    assert_eq!(
        s.guest,
        vec![GuestToken::React(React {
            event: "client.place_failed".into(),
            nth: 1,
            at: 4,
            delay_ms: 250,
            action: ReactAction::Stop("kafka".into(), 1000),
        })]
    );
    assert_eq!(s.guest[0].letter(), 'A');
    assert!(RESERVED.contains('A'));
    refused("disk=none | run A=x", "A=<event>");
    refused("disk=none | run A=x:boom", "the action is");
    refused("disk=none | run A=x:kill-", "not a service name");
    refused("disk=none | run A=x:stop-kafka", "the action is");
    refused("disk=none | run A=x:stop-kafka-0", "at least 1 ms");
    refused("disk=none | run A=x@0:cut", "no @0");
    // Milestone 345: the k-th record of the event
    refused("disk=none | run A=x#1:cut", "#1 is not written");
    refused("disk=none | run A=x#0:cut", "#1 is not written");
    refused("disk=none | run A=x#:cut", "A=x#:cut");
    refused("disk=none | run A=x@3#2:cut", "A=x@3#2:cut");
    refused("disk=none | run A=x+0:cut", "no +0");
    refused("disk=none | run A=x+05:cut", "leading zero");
    refused("disk=none | run A=:cut", "not an assertion id");
    refused("disk=none | run A=a/b:cut", "not an assertion id");
}

/// Milestone 296: the reactions that act inside a call of the workload: a clock step, a stop of
/// the workload's tree or of its threads, and a kill of its processes of a name.
#[test]
fn reactions_inside_the_workload() {
    for s in [
        "disk=none | run E=3.7 A=fuzz.call+20:clock-300",
        "disk=none | run A=fuzz.call:clock+86400",
        "disk=none | run A=fuzz.call+5:stop-workload-500",
        "disk=none | run A=fuzz.call+5:stop-workload/hydo-call#2-3000",
        "disk=none | run A=fuzz.call+50:stop-workload/tokio-rt-*-50",
        "disk=none | run A=fuzz.call+10:kill-workload/harness",
        "disk=none | run A=fuzz.call:kill-workload/harness#2",
    ] {
        round_trip(s);
    }
    let one = |s: &str| match Schedule::parse(s).unwrap().guest.pop() {
        Some(GuestToken::React(r)) => r.action,
        t => panic!("{s}: {t:?}"),
    };
    assert_eq!(
        one("disk=none | run A=x:clock-300"),
        ReactAction::Clock(-300)
    );
    assert_eq!(one("disk=none | run A=x:clock+30"), ReactAction::Clock(30));
    assert_eq!(
        one("disk=none | run A=x:stop-workload-500"),
        ReactAction::Stop("workload".into(), 500)
    );
    assert_eq!(
        one("disk=none | run A=x:stop-workload/hydo-call#2-50"),
        ReactAction::StopThreads(
            ThreadSel {
                name: "hydo-call".into(),
                nth: Some(2)
            },
            50
        )
    );
    assert_eq!(
        one("disk=none | run A=x:kill-workload/harness"),
        ReactAction::KillProcs(ThreadSel {
            name: "harness".into(),
            nth: None
        })
    );
    assert_eq!(one("disk=none | run A=x:clock-300").svc(), None);
    refused("disk=none | run A=x:clock300", "the action is");
    refused("disk=none | run A=x:clock+0", "at least 1");
    refused("disk=none | run A=x:clock-0", "not -0");
    refused("disk=none | run A=x:clock+-3", "at least 1");
    refused("disk=none | run A=x:stop-workload/-50", "not a thread name");
    refused(
        "disk=none | run A=x:stop-workload/abcdefghijklmnopq-50",
        "first 15 bytes",
    );
    refused("disk=none | run A=x:kill-workload/a#0", "counted from #1");
}

/// Milestone 305: the kill at the event's moment, `kill-now-<svc>`, beside the plain kill.
#[test]
fn the_kill_at_the_event() {
    for s in [
        "disk=none | run A=meili.swap_acked@20+3:kill-now-meilisearch",
        "disk=none | run A=x:kill-now-a A=y+5:kill-b",
        "disk=none | run A=x:kill-now-a A=y:cut",
    ] {
        round_trip(s);
    }
    let one = |s: &str| match Schedule::parse(s).unwrap().guest.pop() {
        Some(GuestToken::React(r)) => r.action,
        t => panic!("{s}: {t:?}"),
    };
    assert_eq!(
        one("disk=none | run A=x:kill-now-redis"),
        ReactAction::KillNow("redis".into())
    );
    assert_eq!(
        one("disk=none | run A=x:kill-now-redis").svc(),
        Some("redis")
    );
    // the plain kill is what it was, also of a service whose name starts with "now" (a
    // service name has no "-", so no schedule before Milestone 305 had `kill-now-`)
    assert_eq!(
        one("disk=none | run A=x:kill-redis"),
        ReactAction::Kill("redis".into())
    );
    assert_eq!(
        one("disk=none | run A=x:kill-nowhere"),
        ReactAction::Kill("nowhere".into())
    );
    refused("disk=none | run A=x:kill-now-", "not a service name");
    refused(
        "disk=none | run A=x:kill-now-a A=y:kill-now-b",
        "at most one kill-now reaction",
    );
}

/// Targets beyond one service (Milestone 195): lists, group selectors and partition shapes.
#[test]
fn several_services_and_partitions() {
    for s in [
        "disk=none | run K=n1,n2,n3@5+2",
        "disk=none | run K=nodes.all@5+2 C=9",
        "disk=none | run K=nodes.majority.2@5+2",
        "disk=none | run K=nodes.primary@3+1 P=nodes.minority@6+2",
        "disk=none | run P=nodes.one.1@4~100:2000",
        "disk=none | run X=a,b@3~50",
        "disk=none | run N=n1,n2/n3@3-9:loss,100%",
        "disk=none | run N=a/b/c@0-4:delay,200ms",
        "disk=none | run N=nodes.halves.3@2-8:loss,100%",
        "disk=none | run N=nodes.isolate@2-8:loss,100%",
        "disk=none | run N=nodes.ring@2-8:loss,100%",
        "disk=none | run N=nodes.bridge.1@2-8:loss,100%",
        "disk=none | run N=nodes.primary@2-8:loss,100% K=nodes.one@4+1",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run K=n1,n2@5+2 P=g.majority.1@1+1").unwrap();
    assert_eq!(
        s.guest[0],
        GuestToken::Kill {
            target: Target::List(vec!["n1".into(), "n2".into()]),
            at: 5,
            down: 2,
            term: false
        }
    );
    assert_eq!(
        s.guest[1],
        GuestToken::Pause(Pause::Steps {
            target: Target::Group {
                group: "g".into(),
                sel: Selector::Majority(1)
            },
            at: 1,
            steps: 1
        })
    );
    let n = Schedule::parse("disk=none | run N=g.ring@1-2:loss,100%").unwrap();
    assert_eq!(
        n.guest[0],
        GuestToken::Net {
            target: NetTarget::Shape {
                group: "g".into(),
                shape: Shape::Ring
            },
            from: 1,
            to: 2,
            netem: vec![Netem::Loss(100)]
        }
    );
    refused("disk=none | run K=n1,n1@1+1", "named twice");
    refused("disk=none | run K=n1,@1+1", "not a service name");
    refused("disk=none | run K=g.most@1+1", "not a selector");
    refused("disk=none | run K=g.one.0@1+1", "no .0");
    refused("disk=none | run K=g.all.2@1+1", "takes no index");
    refused("disk=none | run K=g.primary.1@1+1", "takes no index");
    refused("disk=none | run K=G.all@1+1", "not a service name");
    refused("disk=none | run N=a/a@1-2:loss,100%", "one component");
    refused("disk=none | run N=a,b@1-2:loss,100%", "not a service name");
    refused(
        "disk=none | run N=g.cut@1-2:loss,100%",
        "not a partition shape",
    );
    refused("disk=none | run N=g.ring.1@1-2:loss,100%", "takes no index");
    refused("disk=none | run O=a/b@1-2:req:loss,100%", "cut both ways");
    refused(
        "disk=none | run O=g.halves@1-2:req:loss,100%",
        "cut both ways",
    );
    // G= and L= stay one service
    refused("disk=none | run L=a,b@1+1", "not a service name");
}

/// Pauses of the workload (Milestone 216): the timed pause names `workload`, the workload's own
/// process tree (a test program's), to stop it for some guest time from a moment inside a step,
/// as a container's CPU limit does. The language has nothing new: `workload` is a name like a service's, and the
/// host controller and its names check give it the meaning (hydo-control's `names.rs`).
#[test]
fn workload_pauses() {
    for s in [
        "disk=none | run P=workload@0~180:60",
        "disk=none dseed=1 | run P=workload,redis@5~0:1",
        "disk=none pct=5 pctn=10 pctk=3000 | run P=workload@0~5:45",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run P=workload@0~180:60").unwrap();
    assert_eq!(
        s.guest,
        vec![GuestToken::Pause(Pause::Timer {
            target: Target::Service("workload".into()),
            at: 0,
            off_ms: 180,
            dur_ms: 60,
            thread: None,
        })]
    );
    refused("disk=none | run P=workload@0~010:40", "leading zero");
    refused("disk=none | run P=workload@0~10", "<svc>@<at>~<off>:<dur>");
}

/// Answers in another order, requests sent twice, and a cut of one service's link while a step
/// runs (Milestone 393).
#[test]
fn answer_order_and_link_cuts() {
    for s in [
        "disk=none | run H=api.search@0-4:order=2",
        "disk=none | run H=api.search@0-4:order=3,wait=5000,p=50 I=7",
        "disk=none | run H=api.place_order@1-2:twice",
        "disk=none | run N=browser@2~400:3000 I=3",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run N=browser@2~400:3000").unwrap();
    assert_eq!(
        s.guest,
        vec![GuestToken::LinkCut {
            svc: "browser".into(),
            at: 2,
            off_ms: 400,
            dur_ms: 3000,
        }]
    );
    refused("disk=none | run H=api@0-1:order=1", "2 to 8");
    refused("disk=none | run H=api@0-1:order=9", "2 to 8");
    refused("disk=none | run H=api@0-1:twice=2", "takes no value");
    refused(
        "disk=none | run N=browser@2~400",
        "N=<svc>@<at>~<off>:<dur>",
    );
    refused("disk=none | run N=browser@2~400:0", "1 ms or more");
}

/// A pause of threads of the workload (Milestone 226): `workload/<name>[#<k>]`, a thread name as
/// Linux keeps it (15 bytes), with `*` and `?`, and the k-th thread of that name from 1.
#[test]
fn thread_pauses() {
    for s in [
        "disk=none | run P=workload/tests::wal_reco@0~150:500",
        "disk=none | run P=workload/tokio-runtime-w#2@0~5:45",
        "disk=none | run P=workload/C1?CompilerThre@3~0:10",
        "disk=none | run P=workload/rocksdb:*#1@0~1:20",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run P=workload/tokio-runtime-w#2@0~5:45").unwrap();
    assert_eq!(
        s.guest,
        vec![GuestToken::Pause(Pause::Timer {
            target: Target::Service("workload".into()),
            at: 0,
            off_ms: 5,
            dur_ms: 45,
            thread: Some(ThreadSel {
                name: "tokio-runtime-w".into(),
                nth: Some(2),
            }),
        })]
    );
    refused(
        "disk=none | run P=workload/tokio-runtime-worker@0~5:45",
        "write \"tokio-runtime-w\"",
    );
    refused("disk=none | run P=workload/w#0@0~5:45", "counted from #1");
    refused("disk=none | run P=workload/w#01@0~5:45", "leading zero");
    refused("disk=none | run P=workload/@0~5:45", "is not a thread name");
    refused(
        "disk=none | run P=workload/a[b]@0~5:45",
        "is not a thread name",
    );
    refused(
        "disk=none | run P=redis/io_thd@0~5:45",
        "threads of the workload",
    );
    refused("disk=none | run P=workload/w@0+2", "");
}

/// The storage faults of one service (docs/design/storage-faults.md): G= corrupts files in its
/// storage directory, L= is its own power loss.
#[test]
fn storage_faults() {
    for s in [
        "disk=none dseed=0 | run G=n1@10+2:flip",
        "disk=none dseed=0 | run G=n1@10:flip,n=8,file=.blk,seed=1f",
        "disk=none dseed=0 | run G=tigerbeetle_0@5+3:zero,len=65536,seed=a",
        "disk=none dseed=0 | run G=n2@0+1:trunc",
        "disk=none dseed=0 | run G=n2@7+1:trunc,len=100,file=msgs/1.blk",
        "disk=none dseed=0 | run G=n2@7+1:zero,len=512,range=0-65536,seed=4",
        "disk=none dseed=0 | run G=n2@7:flip,n=2,range=4096-8192",
        "disk=none dseed=0 | run L=n1@12+3",
        "disk=cut dseed=0 | run L=n1@12+3 P=n2@13+2 C=20",
        // Milestone 245: a list or a group's selector, and the strict power loss
        "disk=none dseed=0 | run G=n1,n3@10+2:flip,n=4,file=.blk,seed=3",
        "disk=none dseed=0 | run G=nodes.minority@10:trunc,file=.blk",
        "disk=none dseed=0 | run G=nodes.minority.2@10+1:zero,len=4096",
        "disk=none dseed=0 | run G=nodes.all@10+1:flip",
        "disk=none dseed=0 | run L=n1@12+3:strict",
        "disk=cut dseed=0 | run L=n1@12+3:strict P=n2@13+2 C=20",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run G=n1,n3@4:flip L=n2@6+1:strict").unwrap();
    assert_eq!(
        s.guest,
        vec![
            GuestToken::Corrupt {
                target: Target::List(vec!["n1".into(), "n3".into()]),
                at: 4,
                down: None,
                how: Corruption {
                    kind: CorruptKind::Flip,
                    n: None,
                    len: None,
                    range: None,
                    file: None,
                    seed: None,
                },
            },
            GuestToken::PowerLoss {
                svc: "n2".into(),
                at: 6,
                down: 1,
                strict: true,
            },
        ]
    );
    // the k-th service of a list gets the seed plus k; the first keeps the token's own
    let GuestToken::Corrupt { how, .. } = &s.guest[0] else {
        unreachable!()
    };
    assert_eq!(how.nth(0), *how);
    assert_eq!(how.nth(2).seed, Some(2));
    assert_eq!(how.nth(2).to_string(), "flip,seed=2");
    let s = Schedule::parse("disk=none | run G=n1@4+2:flip,n=3,seed=b L=n2@6+1").unwrap();
    assert_eq!(
        s.guest,
        vec![
            GuestToken::Corrupt {
                target: Target::Service("n1".into()),
                at: 4,
                down: Some(2),
                how: Corruption {
                    kind: CorruptKind::Flip,
                    n: Some(3),
                    len: None,
                    range: None,
                    file: None,
                    seed: Some(11),
                },
            },
            GuestToken::PowerLoss {
                svc: "n2".into(),
                at: 6,
                down: 1,
                strict: false,
            },
        ]
    );
    assert_eq!(s.guest[0].letter(), 'G');
    assert_eq!(s.guest[1].letter(), 'L');
    assert!(RESERVED.contains('G') && RESERVED.contains('L'));
    refused("disk=none | run G=n1@4", "<target>@<at>");
    refused("disk=none | run G=n1,n1@4:flip", "named twice");
    refused("disk=none | run G=nodes.most@4:flip", "not a selector");
    refused(
        "disk=none | run L=n1@4+1:harsh",
        "the only word after : is strict",
    );
    refused(
        "disk=none | run L=n1@4+1:",
        "the only word after : is strict",
    );
    refused("disk=none | run L=n1,n2@4+1", "not a service name");
    refused(
        "disk=none | run G=n1@4:melt",
        "flip, zero, trunc, bad or rot",
    );
    refused(
        "disk=none | run G=n1@4:flip,len=3",
        "len= is for zero, trunc, bad and rot",
    );
    refused("disk=none | run G=n1@4:zero,n=3", "n= is for flip only");
    refused("disk=none | run G=n1@4:flip,n=0", "n= is 1 to");
    refused("disk=none | run G=n1@4:flip,n=65", "n= is 1 to");
    refused("disk=none | run G=n1@4:zero,len=0", "len= is 1 to");
    refused("disk=none | run G=n1@4:flip,seed=1,n=2", "in the order");
    refused("disk=none | run G=n1@4:flip,seed=A", "lower-case hex");
    refused("disk=none | run G=n1@4:flip,file=a*b", "file=");
    refused("disk=none | run G=n1@4:flip,file=", "file=");
    refused("disk=none | run G=n1@4:flip,size=1", "unknown key");
    refused("disk=none | run G=n1@4:flip,range=9-9", "from < to");
    refused("disk=none | run G=n1@4:flip,range=9", "range=<from>-<to>");
    refused(
        "disk=none | run G=n1@4:flip,file=x,range=0-9",
        "in the order",
    );
    refused("disk=none | run G=n1@04:flip", "leading zero");
    refused("disk=none | run G=N1@4:flip", "not a service name");
    refused("disk=none | run L=n1@4", "<svc>@<at>+<n>");
    refused("disk=none | run L=n1", "<svc>@<at>+<n>");
}

/// The block faults (Milestone 313, docs/design/block-faults.md): a torn write at a power cut
/// (`torn=`), a misdirected write (`mis=`), latent sector errors on raw sectors (`lse=`) or under
/// a file of a service's storage (`G=...:bad`, `G=...:rot`), and a request that never completes
/// (`hang=`). The Mac and KVM engines apply them; hvx refuses them.
#[test]
fn block_faults() {
    for s in [
        "disk=cut dseed=4 torn=50 | run C=3",
        "disk=cut dseed=4 torn=100:any | run C=3",
        "disk=none dseed=0 mis=7 | run",
        "disk=none dseed=0 mis=7:+16 | run",
        "disk=none dseed=0 mis=7:-2048 | run",
        "disk=none lse=2048+8 | run",
        "disk=none lse=2048+8,9000+1:rot | run",
        "disk=none hang=12 | run",
        "disk=none hang=12+5000 | run",
        "disk=cut dseed=1 torn=25 mis=3 lse=1+1 hang=40+100 | run C=5",
        "disk=none dseed=0 | run G=db@3:bad",
        "disk=none dseed=0 | run G=db@3+1:rot,len=512,range=8192-8193,file=records,seed=2",
        "disk=none dseed=0 | run G=n1,n2@3:bad,len=8192",
    ] {
        round_trip(s);
    }
    // the host side normalises its numbers
    let s = Schedule::parse("disk=cut torn=050 mis=07:16 lse=010+02 hang=03+0100 | run").unwrap();
    assert_eq!(
        s.to_string(),
        "disk=cut torn=50 mis=7:+16 lse=10+2 hang=3+100 | run"
    );
    assert!(matches!(
        s.host_token("torn"),
        Some(HostToken::Torn {
            pct: 50,
            any: false
        })
    ));
    assert!(matches!(
        s.host_token("mis"),
        Some(HostToken::Mis {
            k: 7,
            delta: Some(16)
        })
    ));
    assert!(matches!(
        s.host_token("hang"),
        Some(HostToken::Hang {
            k: 3,
            ms: Some(100)
        })
    ));
    assert_eq!(
        s.block_faults(),
        vec!["torn=50", "mis=7:+16", "lse=10+2", "hang=3+100"]
    );
    let g = Schedule::parse("disk=none | run K=db@4+1 G=db@6:rot,len=512").unwrap();
    assert_eq!(g.block_faults(), vec!["G=db@6:rot,len=512"]);
    assert!(Schedule::parse("disk=none | run G=db@6:flip")
        .unwrap()
        .block_faults()
        .is_empty());
    // what is refused
    refused("disk=none torn=50 | run C=3", "torn= needs disk=cut");
    refused("disk=cut torn=0 | run", "1 to 100");
    refused("disk=cut torn=101 | run", "1 to 100");
    refused("disk=cut torn=50:all | run", "only mode");
    refused("disk=none mis=0 | run", "counted from 1");
    refused("disk=none mis=3:0 | run", "the distance is 1 to");
    refused("disk=none mis=3:-4194304 | run", "the distance is 1 to");
    refused("disk=none lse=5 | run", "<sector>+<count>");
    refused("disk=none lse=5+0 | run", "the count is 1 to");
    refused("disk=none lse=5+2049 | run", "the count is 1 to");
    refused("disk=none lse=5+1:err | run", "only mode");
    refused(
        "disk=none lse=1+1,2+1,3+1,4+1,5+1,6+1,7+1,8+1,9+1,10+1,11+1,12+1,13+1,14+1,15+1,16+1,17+1 | run",
        "at most 16",
    );
    refused("disk=none hang=0 | run", "counted from 1");
    refused("disk=none hang=3+0 | run", "the delay is 1 to");
    refused("disk=none hang=3+3600001 | run", "the delay is 1 to");
    refused("disk=none hang=3 hang=4 | run", "twice");
    refused("disk=none | run G=db@3:bad,n=2", "n= is for flip only");
    refused(
        "disk=none | run G=db@3:wipe",
        "flip, zero, trunc, bad or rot",
    );
}

/// Upgrades (Milestone 238, docs/design/upgrades.md): `U=<target>@<at>[/<gap>][+<back>]:<version>`
/// switches services to another version of themselves; several services one after another, the
/// k-th `gap` steps after the one before it, and back to the version they ran before with `+`.
#[test]
fn upgrades() {
    for s in [
        "disk=none dseed=0 | run U=etcd1@10:3.6.0",
        "disk=none dseed=0 | run U=etcd1@10+5:3.6.0-rc.2",
        "disk=none dseed=0 | run U=etcd1,etcd2,etcd3@4:v2",
        "disk=none dseed=0 | run U=nodes.all@4/6:3.6.0",
        "disk=none dseed=0 | run U=nodes.all@4/6+2:3.6.0",
        "disk=none dseed=0 | run U=nodes.one.2@0:new_1",
        "disk=none dseed=0 | run U=etcd1@10:3.6.0 U=etcd1@20:3.5.5",
        "disk=cut dseed=0 | run U=n1@3:b K=n2@5+2 C=20",
        // Milestone 392: a switch while the step runs
        "disk=none | run U=web@2~1500:2.8.0",
        "disk=none | run U=nodes.all@4~0/2+1:3.6.0",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run U=web@2~1500+1:new").unwrap();
    let GuestToken::Upgrade(u) = &s.guest[0] else {
        panic!("not an upgrade: {:?}", s.guest[0])
    };
    assert_eq!((u.at, u.off, u.back), (2, Some(1500), Some(1)));
    assert!(Schedule::parse("disk=none | run U=web@2~:new").is_err());
    assert!(Schedule::parse("disk=none | run U=web@2~01:new").is_err());
    let s = Schedule::parse("disk=none | run U=nodes.all@4/6+2:3.6.0").unwrap();
    let GuestToken::Upgrade(u) = &s.guest[0] else {
        panic!("not an upgrade: {:?}", s.guest[0])
    };
    assert_eq!(s.guest[0].letter(), 'U');
    assert!(RESERVED.contains('U'));
    assert_eq!(
        *u,
        Upgrade {
            target: Target::Group {
                group: "nodes".into(),
                sel: Selector::All
            },
            at: 4,
            off: None,
            gap: 6,
            back: Some(2),
            version: "3.6.0".into(),
        }
    );
    // a rolling upgrade with rollbacks: each service's rollback 2 steps after its own switch
    let names: Vec<String> = ["a", "b", "c"].iter().map(|x| x.to_string()).collect();
    let sw = u.switches(&names);
    let w: Vec<(u64, &str, Option<&str>)> = sw
        .iter()
        .map(|w| (w.step, w.service.as_str(), w.version.as_deref()))
        .collect();
    let want = vec![
        (4, "a", Some("3.6.0")),
        (6, "a", None),
        (10, "b", Some("3.6.0")),
        (12, "b", None),
        (16, "c", Some("3.6.0")),
        (18, "c", None),
    ];
    assert_eq!(w, want);
    assert_eq!(u.last_step(3), 18);
    // without a gap, every service before the same step, in the target's order
    let s0 = Schedule::parse("| run U=a,b@3+1:v2").unwrap();
    let GuestToken::Upgrade(u0) = &s0.guest[0] else {
        panic!("not an upgrade")
    };
    let steps: Vec<(u64, String)> = u0
        .switches(&names[..2])
        .into_iter()
        .map(|w| (w.step, w.service))
        .collect();
    assert_eq!(
        steps,
        vec![
            (3, "a".to_string()),
            (3, "b".to_string()),
            (4, "a".to_string()),
            (4, "b".to_string())
        ]
    );
    assert!(version_name_ok("3.6.0-rc.2") && version_name_ok("v2") && version_name_ok("new_1"));
    assert!(!version_name_ok("-x") && !version_name_ok("") && !version_name_ok("a:b"));
    refused("disk=none | run U=etcd1@10", "U=<service");
    refused("disk=none | run U=etcd1:3.6", "U=<service");
    refused("disk=none | run U=etcd1@10:", "not a version name");
    refused("disk=none | run U=etcd1@10:3,6", "not a version name");
    refused("disk=none | run U=etcd1@10+0:3.6", "at least one step");
    refused("disk=none | run U=nodes.all@10/0:3.6", "write no /0");
    refused("disk=none | run U=etcd1@10/2:3.6", "one service takes none");
    refused("disk=none | run U=etcd1@010:3.6", "leading zero");
    refused("disk=none | run U=Etcd1@10:3.6", "not a service name");
}

/// A corruption's file and places are a pure function of the token and the directory's files.
#[test]
fn corruption_plans() {
    let files = vec![
        ("msgs/1.blk".to_string(), 1000u64),
        ("meta.inf".to_string(), 10),
        ("empty".to_string(), 0),
        ("msgs/2.blk".to_string(), 50),
    ];
    let c = |t: &str| match GuestToken::parse(t).unwrap() {
        GuestToken::Corrupt { how, .. } => how,
        _ => unreachable!(),
    };
    let flip = c("G=n1@1:flip,n=4,file=.blk,seed=7");
    let (f, e) = flip.plan(&files).unwrap();
    assert!(f.ends_with(".blk"), "{f}");
    assert_eq!(e.len(), 4);
    let mut rev = files.clone();
    rev.reverse();
    assert_eq!(
        flip.plan(&rev),
        flip.plan(&files),
        "the listing order does not matter"
    );
    for e in &e {
        let Edit::Flip { off, bit } = e else {
            panic!("{e:?}")
        };
        assert!(*bit < 8);
        assert!(*off < if f == "msgs/1.blk" { 1000 } else { 50 });
    }
    assert_eq!(c("G=n1@1:flip,file=nothing").plan(&files), None);
    assert_eq!(
        c("G=n1@1:flip,file=empty").plan(&files),
        None,
        "an empty file has no bits"
    );
    let (f, e) = c("G=n1@1:zero,len=4096,file=meta").plan(&files).unwrap();
    assert_eq!(
        (f.as_str(), e),
        ("meta.inf", vec![Edit::Zero { off: 0, len: 10 }])
    );
    let (_, e) = c("G=n1@1:trunc,len=3,file=meta").plan(&files).unwrap();
    assert_eq!(e, vec![Edit::Trunc { size: 7 }]);
    // range=: the places within [from, to); a file no longer than from does not qualify
    let (f, e) = c("G=n1@1:flip,n=16,range=100-200,seed=9")
        .plan(&files)
        .unwrap();
    assert_eq!(f, "msgs/1.blk");
    for e in &e {
        let Edit::Flip { off, .. } = e else { panic!() };
        assert!((100..200).contains(off), "{off}");
    }
    let (_, e) = c("G=n1@1:zero,len=4096,range=900-2000,file=1.blk")
        .plan(&files)
        .unwrap();
    assert_eq!(e, vec![Edit::Zero { off: 900, len: 100 }]);
    let (_, e) = c("G=n1@1:trunc,len=10,range=0-500,file=1.blk")
        .plan(&files)
        .unwrap();
    assert_eq!(e, vec![Edit::Trunc { size: 490 }]);
    assert_eq!(c("G=n1@1:flip,range=1000-2000").plan(&files), None);
    let (_, e) = c("G=n1@1:trunc,file=meta,seed=5").plan(&files).unwrap();
    let Edit::Trunc { size } = e[0] else { panic!() };
    assert!(size < 10);
    // another seed may choose another file; the same seed always the same one
    let a = c("G=n1@1:flip,seed=1").plan(&files);
    assert_eq!(a, c("G=n1@1:flip,seed=1").plan(&files));
}

/// `<seed>`, `<outdir>` or an ellipsis: a pattern in the text, not a schedule.
fn placeholder(s: &str) -> bool {
    if s.contains('…') || s.contains("...") {
        return true;
    }
    s.match_indices('<').any(|(i, _)| {
        let rest = &s[i + 1..];
        rest.find('>')
            .is_some_and(|j| !rest[..j].contains(['@', '=', ' ', ':']))
    })
}

/// Every hand-written schedule in the documentation (`...| run ...` in backticks, or inside
/// `hydo run "..."`, also in table cells with `\|`) either parses and prints back unchanged, or is
/// a placeholder (a `<...>` or an ellipsis).
#[test]
fn documentation_schedules() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut files = vec![
        top.join("AGENTS.md"),
        top.join("docs/CURRENT-STATE.md"),
        top.join("docs/OPEN-ITEMS.md"),
        top.join("docs/MILESTONES.md"),
        top.join("README.md"),
        top.join("docs/INSTALL.md"),
        top.join("docs/YOUR-PROJECT.md"),
        top.join("docs/HISTORY.md"),
        top.join("docs/REBASELINE.md"),
        top.join("hydo/onboard/MANIFEST.md"),
        top.join("hydo/dist/linux/QUICKSTART-linux.md"),
        top.join("hydo/dist/mac/QUICKSTART-mac.md"),
    ];
    for d in ["hydo/onboard/examples", "hydo/onboard/examples-mac"] {
        if let Ok(rd) = std::fs::read_dir(top.join(d)) {
            for e in rd.flatten() {
                files.push(e.path().join("RESULTS.md"));
                files.push(e.path().join("README.md"));
            }
        }
    }
    let (mut ok, mut placeholders) = (0, 0);
    let mut bad = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        for (i, chunk) in text.split('`').enumerate() {
            if i % 2 == 0 || !chunk.contains("| run") {
                continue;
            }
            // a Markdown line break inside the backticks is one space when rendered
            // ... and `\|` inside a table cell is a '|'
            let chunk = chunk
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace("\\|", "|");
            let chunk = chunk.as_str();
            let s = chunk
                .strip_prefix("hydo run \"")
                .or_else(|| chunk.strip_prefix("hydo repro \""))
                .and_then(|x| x.split('"').next())
                .unwrap_or(chunk);
            if !s.starts_with("disk=") && !s.starts_with("dseed=") {
                continue; // not a schedule (a command line that only mentions one)
            }
            if placeholder(s) {
                placeholders += 1;
                continue;
            }
            match Schedule::parse(s) {
                Ok(p) if p.to_string() == s => ok += 1,
                Ok(p) => bad.push(format!("{}: {s:?} prints as {p:?}", f.display())),
                Err(e) => bad.push(format!("{}: {s:?}: {e}", f.display())),
            }
        }
    }
    eprintln!("documentation: {ok} schedules round-trip, {placeholders} placeholders skipped");
    assert!(ok > 30, "{ok}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// The subsets, selectors and partition shapes of Milestone 195 (target.rs).

fn members(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("n{i}")).collect()
}

#[test]
fn target_subsets_in_order() {
    assert_eq!(binomial(5, 2), 10);
    assert_eq!(binomial(3, 0), 1);
    assert_eq!(binomial(2, 3), 0);
    let all: Vec<Vec<usize>> = (0..10).map(|i| subset(5, 2, i)).collect();
    assert_eq!(all[0], [0, 1]);
    assert_eq!(all[3], [0, 4]);
    assert_eq!(all[4], [1, 2]);
    assert_eq!(all[9], [3, 4]);
    assert_eq!(subset(5, 2, 10), [0, 1]);
    assert_eq!(subset(3, 3, 7), [0, 1, 2]);
}

#[test]
fn target_selectors_pick() {
    let g = members(3);
    assert_eq!(Selector::One(1).pick(&g).unwrap(), ["n2"]);
    assert_eq!(Selector::One(4).pick(&g).unwrap(), ["n2"]);
    assert_eq!(Selector::Minority(0).pick(&g).unwrap(), ["n1"]);
    assert_eq!(Selector::Majority(2).pick(&g).unwrap(), ["n2", "n3"]);
    assert_eq!(Selector::All.pick(&g).unwrap(), ["n1", "n2", "n3"]);
    assert_eq!(Selector::Primary.pick(&g), None);
    assert_eq!(Selector::Minority(0).pick(&members(1)), None);
    assert_eq!(Selector::Majority(0).pick(&members(5)).unwrap().len(), 3);
}

#[test]
fn target_shapes_cut() {
    let g = members(3);
    let l = Shape::Isolate(1).links(&g, None).unwrap();
    assert_eq!(
        l,
        [("n1", "n2"), ("n2", "n1"), ("n2", "n3"), ("n3", "n2")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
    );
    assert_eq!(Shape::Primary.links(&g, Some("n2")).unwrap(), l);
    assert_eq!(Shape::Primary.links(&g, Some("x")), None);
    // ring of 3: each member hears itself and the next one
    let r = Shape::Ring.links(&g, None).unwrap();
    assert_eq!(
        r,
        [("n3", "n1"), ("n1", "n2"), ("n2", "n3")].map(|(a, b)| (a.to_string(), b.to_string()))
    );
    // ring of 5: every member hears three, two cut towards each member
    let r5 = Shape::Ring.links(&members(5), None).unwrap();
    assert_eq!(r5.len(), 10);
    // bridge of 5 at n3: n1,n2 against n4,n5
    let b = Shape::Bridge(2).links(&members(5), None).unwrap();
    assert_eq!(b.len(), 8);
    assert!(!b.iter().any(|(a, c)| a == "n3" || c == "n3"));
    // halves of 4: two against two
    assert_eq!(Shape::Halves(0).links(&members(4), None).unwrap().len(), 8);
    assert_eq!(Shape::Ring.links(&members(2), None), None);
    let c = component_links(&[vec!["a".into()], vec!["b".into(), "c".into()]]);
    assert_eq!(c.len(), 4);
}

// ---------------------------------------------------------------- clock steps to a time

fn utc_at(y: i64, mo: u32, d: u32, h: i64, mi: i64, s: i64) -> i64 {
    days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + s
}

fn p(t: &str) -> ClockPoint {
    ClockPoint::parse(t, "T=").unwrap_or_else(|e| panic!("{t}: {e}"))
}

/// Clock steps to a time (`T=<at>:@<point>`): the civil calendar the points count in.
#[test]
fn clock_point_calendar() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2000, 3, 1), 11017);
    for z in [-800_000i64, -1, 0, 1, 11016, 11017, 20_000, 2_000_000] {
        let (y, m, d) = civil_from_days(z);
        assert_eq!(days_from_civil(y, m, d), z);
    }
    assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
}

/// Where a clock point steps the clock to, from a given clock value.
#[test]
fn clock_point_next_instant() {
    // Lago's example: 2026-11-30 23:55 UTC
    let now = utc_at(2026, 11, 30, 23, 55, 0);
    assert_eq!(now, 1796082900);
    assert_eq!(
        p("@month+10m").next_after(now),
        utc_at(2026, 12, 1, 0, 10, 0)
    );
    assert_eq!(p("@:10").next_after(now), utc_at(2026, 12, 1, 0, 10, 0));
    assert_eq!(p("@:10-2s").next_after(now), utc_at(2026, 12, 1, 0, 9, 58));
    assert_eq!(p("@00:10").next_after(now), utc_at(2026, 12, 1, 0, 10, 0));
    assert_eq!(p("@23:56").next_after(now), utc_at(2026, 11, 30, 23, 56, 0));
    assert_eq!(p("@23:55").next_after(now), utc_at(2026, 12, 1, 23, 55, 0));
    assert_eq!(p("@hour").next_after(now), utc_at(2026, 12, 1, 0, 0, 0));
    assert_eq!(p("@day").next_after(now), utc_at(2026, 12, 1, 0, 0, 0));
    assert_eq!(p("@year").next_after(now), utc_at(2027, 1, 1, 0, 0, 0));
    assert_eq!(
        p("@month-1m").next_after(now),
        utc_at(2026, 11, 30, 23, 59, 0)
    );
    // the offset decides which boundary is next: at 00:05 on the 1st, @month+10m is 00:10
    let now = utc_at(2026, 12, 1, 0, 5, 0);
    assert_eq!(
        p("@month+10m").next_after(now),
        utc_at(2026, 12, 1, 0, 10, 0)
    );
    assert_eq!(p("@month").next_after(now), utc_at(2027, 1, 1, 0, 0, 0));
    // December to January, and a leap day
    assert_eq!(
        p("@month").next_after(utc_at(2026, 12, 31, 12, 0, 0)),
        utc_at(2027, 1, 1, 0, 0, 0)
    );
    assert_eq!(
        p("@day").next_after(utc_at(2028, 2, 28, 1, 0, 0)),
        utc_at(2028, 2, 29, 0, 0, 0)
    );
    // always forward, also exactly at a boundary
    let b = utc_at(2026, 12, 1, 0, 10, 0);
    assert_eq!(p("@:10").next_after(b), b + 3600);
    assert_eq!(p("@:10:30").next_after(b), b + 30);
}

/// A clock point's one spelling, and what is refused.
#[test]
fn clock_point_text() {
    for s in [
        "disk=none | run T=0:@month+10m",
        "disk=none | run T=0:@:10-2s",
        "disk=none dseed=1 | run K=redis@1+4 T=3:@00:10",
        "disk=cut dseed=1 | run C=6 T=2:@day+1h",
    ] {
        round_trip(s);
    }
    let t = Schedule::parse("disk=none | run T=3:@:10").unwrap();
    match &t.guest[0] {
        GuestToken::ClockTo { at, to } => {
            assert_eq!(*at, 3);
            assert_eq!(to.every, Every::Hour { m: 10, s: 0 });
            assert_eq!(to.offset, 0);
            assert_eq!(t.guest[0].letter(), 'T');
        }
        g => panic!("{g:?}"),
    }
    // the fixed steps keep their meaning
    let t = Schedule::parse("disk=none | run T=3:-30").unwrap();
    assert!(matches!(
        t.guest[0],
        GuestToken::Clock { at: 3, delta: -30 }
    ));
    refused("disk=none | run T=3:@00:10:00", "write \"@00:10\"");
    refused("disk=none | run T=3:@noon", "is not @HH:MM");
    for t in [
        "@00:10",
        "@23:59:59",
        "@:10",
        "@:10:30",
        "@hour",
        "@day",
        "@month",
        "@year",
        "@month+10m",
        "@:10-2s",
        "@day+1d2h3m4s",
        "@hour-59m59s",
    ] {
        assert_eq!(p(t).to_string(), t);
    }
    let no = |t: &str, why: &str| {
        let e = ClockPoint::parse(t, "T=").unwrap_err().message;
        assert!(e.contains(why), "{t}: {e}");
    };
    no("00:10", "starts with @");
    no("@00:10:00", "write \"@00:10\"");
    no("@month+600s", "write \"@month+10m\"");
    no("@month+0s", "without the offset");
    no("@month+", "needs a number");
    no("@24:00", "above 23");
    no("@0:10", "two digits");
    no("@:60", "above 59");
    no("@week", "is not @HH:MM");
    no("@month+10", "<number><unit>");
    no("@month+10w", "not s, m, h or d");
    no("@month+4000d", "ten years");
}

/// One service's own clock (`T=<svc>@<at>:<change>`, Milestone 372): a step in seconds or
/// milliseconds, or a drift in millionths, each with one spelling; the other forms of `T=` keep
/// their meaning, and the letter is `T` for all of them.
#[test]
fn service_clocks() {
    for s in [
        "disk=none | run T=n2@5:-30",
        "disk=none | run T=n2@5:30",
        "disk=none | run T=n2@0:1500ms",
        "disk=none | run T=n2@0:-250ms",
        "disk=none | run T=n2@3:200ppm",
        "disk=none | run T=n2@3:-50ppm",
        "disk=none | run T=n2@7:0ppm",
        "disk=none | run T=n1@0:2 T=n2@0:-2 T=4:-300",
    ] {
        round_trip(s);
    }
    let t = Schedule::parse("disk=none | run T=lease_b@1:1500ms").unwrap();
    match &t.guest[0] {
        GuestToken::ServiceClock { svc, at, change } => {
            assert_eq!(svc, "lease_b");
            assert_eq!(*at, 1);
            assert_eq!(*change, ServiceClockChange::Step(1500));
            assert_eq!(t.guest[0].letter(), 'T');
        }
        g => panic!("{g:?}"),
    }
    let t = Schedule::parse("disk=none | run T=n2@1:-3").unwrap();
    assert!(matches!(
        &t.guest[0],
        GuestToken::ServiceClock {
            change: ServiceClockChange::Step(-3000),
            ..
        }
    ));
    refused(
        "disk=none | run T=n2@5:2000ms",
        "write whole seconds without ms: 2",
    );
    refused("disk=none | run T=n2@5:0ms", "write 0, not 0ms");
    refused(
        "disk=none | run T=n2@5:+3",
        "a service's clock takes a step",
    );
    refused("disk=none | run T=n2@5:1000000ppm", "at most 999999 ppm");
    refused("disk=none | run T=n2@5:@hour", "not a point");
    refused("disk=none | run T=N2@5:3", "is not a service name");
    refused("disk=none | run T=n2@05:3", "leading zero");
    refused(
        "disk=none | run T=n2@5:1.5",
        "a service's clock takes a step",
    );
}

/// Milestone 374: a forward clock step written with its sign (RabbitMQ, open item 191) reads as
/// the step without it and prints without it, so the guest sees one text for one step.
#[test]
fn a_forward_clock_step_takes_its_plus_sign() {
    let p = Schedule::parse("disk=none | run T=10:+120").unwrap();
    assert_eq!(p, Schedule::parse("disk=none | run T=10:120").unwrap());
    assert_eq!(p.to_string(), "disk=none | run T=10:120");
    assert_eq!(p.guest_text(), "run T=10:120");
    assert_eq!(
        Schedule::canonical("disk=none | run T=10:+120 C=12").as_deref(),
        Some("disk=none | run T=10:120 C=12")
    );
    assert!(!Schedule::is_canonical("disk=none | run T=10:+120"));
    refused("disk=none | run T=10:++120", "a forward step is +<seconds>");
    refused("disk=none | run T=10:+-120", "a forward step is +<seconds>");
    refused("disk=none | run T=10:+0", "a forward step is +<seconds>");
    round_trip("disk=none | run T=10:-120");
    assert_eq!(Schedule::canonical("no bar"), None);
}

/// Milestone 401: a graceful stop (`K=...:term`, the reaction `term-<svc>`) and a change of a
/// cluster's members (`J=`).
#[test]
fn graceful_stops_and_membership_changes() {
    for s in [
        "disk=none | run K=rq3@20+3:term",
        "disk=none | run K=nodes.majority@5+2:term",
        "disk=none | run A=rq.queued_acked+5:term-rq3",
        "disk=none | run J=rq2@22",
        "disk=none | run J=nodes.one.1@22+4",
        "disk=none | run J=rq1,rq2@3+1 L=rq2@20+5",
    ] {
        round_trip(s);
    }
    let s = Schedule::parse("disk=none | run K=rq3@20+3:term J=nodes.primary@4+2").unwrap();
    assert_eq!(
        s.guest[0],
        GuestToken::Kill {
            target: Target::Service("rq3".into()),
            at: 20,
            down: 3,
            term: true
        }
    );
    assert_eq!(
        s.guest[1],
        GuestToken::Member {
            target: Target::Group {
                group: "nodes".into(),
                sel: hydo_schedule::Selector::Primary
            },
            at: 4,
            back: Some(2)
        }
    );
    assert_eq!(s.guest[1].letter(), 'J');
    assert!(RESERVED.contains('J'));
    let r = Schedule::parse("disk=none | run A=rq.queued_acked+5:term-rq3").unwrap();
    match &r.guest[0] {
        GuestToken::React(a) => {
            assert_eq!(a.action, hydo_schedule::ReactAction::Term("rq3".into()));
            assert_eq!(a.action.svc(), Some("rq3"));
        }
        t => panic!("not a reaction: {t:?}"),
    }
    refused(
        "disk=none | run K=rq3@20+3:soft",
        "the only word after : is term",
    );
    refused("disk=none | run J=rq2", "<target>@<at>[+<back>]");
    refused("disk=none | run J=rq2@3+0", "+<back> is at least 1");
    refused("disk=none | run A=e:term-", "not a service name");
}
