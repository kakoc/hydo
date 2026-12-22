//! Replay the recorded lock-step transcripts (`tests/lockstep/*.txt`, written by
//! `examples/lockstep_check.rs` on the bare-metal machine on the Redis agent image, M145
//! (M118's were of the shell-init image), and `agent-*.txt` by `examples/agent_boot_check.rs`
//! on both engines, M121; never edited) through the
//! typed client: every engine line parses, every host line is what the client writes for the
//! same call, and the protocol's ordering rules hold (stop numbers count up by one, a resumed run
//! repeats its snapshot's stop number, every command but CONT/END gets exactly one answer, the
//! run ends with one RESULT).

use hydo_engine::lockstep::{
    ChanLink, HostCmd, Link, Lockstep, Next, SendAnswer, SnapAnswer, TextLink,
};
use hydo_engine::protocol::{EngineMsg, HostMsg};
use std::io::Cursor;
use std::path::PathBuf;

fn transcripts() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/lockstep");
    let mut v: Vec<(String, String)> = std::fs::read_dir(&dir)
        .expect("tests/lockstep")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    v.sort();
    assert!(v.len() >= 4, "the recorded transcripts are missing");
    v
}

/// Drive a client over the engine half of a transcript, issuing the host half's commands through
/// the typed API; the bytes it writes must be the host half exactly, and its own transcript must
/// be the recorded one. `chan`: over the in-process link (the engine half as values, M142),
/// else over the text link.
fn replay(name: &str, text: &str, chan: bool) {
    // serve: the first line is the CTL/RESUME request; an agent image's controlled boot has none
    // on stdin (M121: `agent-boot-*`, `agent-one-*`). A CTL restores the host's S1 and starts like
    // a RESUME (why=resume, S1's number; the shell images' CTL, which started with why=start,
    // went in M145).
    let request = text.starts_with("< RESUME ") || text.starts_with("< CTL ");
    let resume = request;
    assert!(
        request || name.starts_with("agent-boot") || name.starts_with("agent-one"),
        "{name}: no request line"
    );
    let body: Vec<&str> = text.lines().skip(request as usize).collect();
    let engine: String = body
        .iter()
        .filter_map(|l| l.strip_prefix("> "))
        .map(|l| format!("{l}\n"))
        .collect();
    let host: Vec<HostCmd> = body
        .iter()
        .filter_map(|l| l.strip_prefix("< "))
        .map(|l| HostCmd::parse(l).unwrap_or_else(|| panic!("{name}: host line {l:?}")))
        .collect();
    // M142: every engine line of both engines is a protocol value that prints back byte for byte
    for l in body.iter().filter_map(|l| l.strip_prefix("> ")) {
        let m = EngineMsg::parse(l);
        assert!(
            !matches!(m, EngineMsg::Other(_)),
            "{name}: engine line {l:?}"
        );
        assert_eq!(m.line(), *l, "{name}: the value's line");
    }
    let (htx, hrx) = std::sync::mpsc::channel::<HostMsg>();
    let (etx, erx) = std::sync::mpsc::channel::<EngineMsg>();
    for l in engine.lines() {
        etx.send(EngineMsg::parse(l)).unwrap();
    }
    drop(etx);
    let mut cl = ChanLink::new(htx, erx);
    let mut tl = TextLink::new(Cursor::new(engine.into_bytes()), Vec::new());
    let link: &mut dyn Link = if chan { &mut cl } else { &mut tl };
    let mut log = Vec::new();
    let want_log: String = body.iter().map(|l| format!("{l}\n")).collect();
    let mut s = Lockstep::new(link).with_log(&mut log);
    let mut cmds = host.iter();
    let mut last_n = None;
    let mut first_stop = true;
    let result = loop {
        match s.next_stop().unwrap_or_else(|e| panic!("{name}: {e}")) {
            Next::Done(r) => break r,
            Next::Stop(rep) => {
                let n = rep.stop.n;
                if let Some(prev) = last_n {
                    assert_eq!(n, prev + 1, "{name}: stop numbers");
                } else if !resume {
                    assert_eq!(n, 1, "{name}: the first stop is number 1");
                }
                assert_eq!(
                    first_stop && resume,
                    rep.stop.why == hydo_engine::lockstep::StopWhy::Resume,
                    "{name}: a resumed run starts with why=resume"
                );
                first_stop = false;
                last_n = Some(n);
                for e in &rep.events {
                    assert!(e.at <= rep.stop.at, "{name}: an event after its stop");
                }
                // the commands at this stop, up to CONT or END
                loop {
                    match cmds
                        .next()
                        .unwrap_or_else(|| panic!("{name}: no command at stop {n}"))
                    {
                        HostCmd::Send { at, bytes } => match s.send(*at, bytes).unwrap() {
                            SendAnswer::Typed { at: t, .. } => {
                                assert!(*at <= t && t == rep.stop.at)
                            }
                            SendAnswer::Queued { at: q, .. } => {
                                assert!(q == *at && q > rep.stop.at)
                            }
                        },
                        HostCmd::Ack(id) => {
                            s.ack(*id).unwrap().unwrap();
                        }
                        HostCmd::Snap { name: sn, retype } => {
                            if let SnapAnswer::Taken { at, .. } = s.snap(sn, *retype).unwrap() {
                                assert_eq!(at, rep.stop.at);
                            }
                        }
                        HostCmd::DiskOff => {
                            s.diskoff().unwrap().unwrap();
                        }
                        HostCmd::Time(t) => {
                            s.timing(t).unwrap().unwrap();
                        }
                        HostCmd::Disk(t) => {
                            s.disk(t).unwrap().unwrap();
                        }
                        HostCmd::Dump(p) => {
                            s.dump(p).unwrap().unwrap();
                        }
                        HostCmd::Resources(p) => {
                            s.resources(p).unwrap().unwrap();
                        }
                        HostCmd::Reboot => {
                            s.reboot().unwrap().unwrap();
                            break;
                        }
                        HostCmd::Cut => {
                            s.cut().unwrap().unwrap();
                            break;
                        }
                        HostCmd::Cont => {
                            s.cont().unwrap();
                            break;
                        }
                        HostCmd::Quiet => {
                            s.quiet().unwrap().unwrap();
                        }
                        HostCmd::End(v) => {
                            let r = s.end(v.as_deref()).unwrap();
                            assert!(cmds.next().is_none());
                            let w = written(chan, &hrx, &tl);
                            check_host(name, &w, &host);
                            assert_eq!(String::from_utf8_lossy(&log), want_log, "{name}");
                            assert!(r.extra("stops").is_some());
                            return;
                        }
                    }
                }
            }
        }
    };
    assert!(cmds.next().is_none(), "{name}: commands after the RESULT");
    let w = written(chan, &hrx, &tl);
    check_host(name, &w, &host);
    assert_eq!(
        String::from_utf8_lossy(&log),
        want_log,
        "{name}: transcript"
    );
    assert_eq!(
        result.extra("stops").map(|v| v.parse::<u64>().unwrap()),
        last_n,
        "{name}: stops= is the last stop's number"
    );
    assert!(result.extra("typed").is_some() && result.extra("inh").is_some());
}

/// What the client sent: the values over the channel, or the text link's bytes.
fn written(
    chan: bool,
    hrx: &std::sync::mpsc::Receiver<HostMsg>,
    tl: &TextLink<Cursor<Vec<u8>>, Vec<u8>>,
) -> Vec<u8> {
    if chan {
        hrx.try_iter()
            .map(|m| format!("{}\n", m.line()))
            .collect::<String>()
            .into_bytes()
    } else {
        tl.writer().clone()
    }
}

fn check_host(name: &str, written: &[u8], host: &[HostCmd]) {
    let want: String = host.iter().map(|c| format!("{}\n", c.line())).collect();
    assert_eq!(
        String::from_utf8_lossy(written),
        want,
        "{name}: the client wrote other host lines"
    );
}

#[test]
fn recorded_transcripts_replay() {
    for (name, text) in transcripts() {
        replay(&name, &text, false);
        replay(&name, &text, true);
    }
}

#[test]
fn agent_boot_transcripts() {
    // M121: a controlled boot from the first instruction (icount or exit 0), the host's S0 and S1,
    // and a CTL from that S1 that continues the boot's stop numbers
    let all = transcripts();
    let mut seen = 0;
    for eng in ["hvx", "hvm"] {
        let Some(boot) = all
            .iter()
            .find(|(f, _)| *f == format!("agent-boot-{eng}.txt"))
        else {
            continue;
        };
        seen += 1;
        let boot = &boot.1;
        assert!(
            boot.starts_with("> STOP boot at=0 n=1 phase=boot why=start\n"),
            "{eng}"
        );
        let snap = |name: &str| {
            boot.lines()
                .find_map(|l| l.strip_prefix(&format!("> OK snap {name} at=")))
                .map(|r| r.split(' ').next().unwrap().to_string())
                .unwrap_or_else(|| panic!("{eng}: no SNAP {name}"))
        };
        let (s0, s1) = (snap("S0"), snap("S1"));
        // S0 is the stop where the agent's hello was seen
        let hello = boot
            .lines()
            .find(|l| l.contains("\"ev\":\"hello\""))
            .unwrap();
        assert!(
            hello.starts_with(&format!("> EVENT boot at={s0} ")),
            "{eng}: {hello}"
        );
        let ctl = &all
            .iter()
            .find(|(f, _)| *f == format!("agent-s1-{eng}.txt"))
            .unwrap()
            .1;
        let first = ctl.lines().find(|l| l.starts_with("> STOP ")).unwrap();
        let s1_stop = boot
            .lines()
            .take_while(|l| !l.starts_with("> OK snap S1 "))
            .filter(|l| l.starts_with("> STOP "))
            .last()
            .unwrap();
        let n = s1_stop
            .split(" n=")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap();
        assert_eq!(
            first,
            format!("> STOP s1a at={s1} n={n} phase=workload why=resume"),
            "{eng}"
        );
    }
    assert!(seen > 0, "no agent-boot transcript");
}

#[test]
fn transcripts_show_the_rules() {
    let all = transcripts();
    let get = |n: &str| &all.iter().find(|(f, _)| f == n).unwrap().1;
    // a send queued for an exact point is typed there: the run calls before it are capped so
    // that a stop falls on it
    let t = get("at2000-a.txt");
    let queued = t
        .lines()
        .find_map(|l| l.strip_prefix("> OK send id=2 queued="))
        .unwrap();
    assert!(t.contains(&format!("> SENT at2000-a id=2 at={queued}\n")));
    assert!(t.contains(&format!("> STOP at2000-a at={queued} ")));
    // the snapshot rule: refused while typed input is unacknowledged, then taken with retype,
    // and the continuation types it again at the snapshot's icount
    let base = get("same-base.txt");
    assert!(base.contains("> ERR snap same unacked=3"));
    let at = base
        .lines()
        .find_map(|l| l.strip_prefix("> OK snap same at="))
        .and_then(|r| r.split(' ').next())
        .unwrap();
    let cont = get("same-c1.txt");
    assert!(cont.contains(&format!("> SENT same-c1 id=3 at={at} retype=1\n")));
}
