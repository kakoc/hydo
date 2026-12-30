//! The engine on the scripted vCPU (`hydo_kvm::script`): the protocol, the clock, the PIC and the
//! timer, the interrupt rule, snapshots and fingerprints, with no KVM. The guest program
//! initializes the PIC as Linux does, arms the hydo timer, idles in HLT, counts ticks in its
//! interrupt handler (EOI, re-arm), reads the clock, prints its verdict and halts.

use crate::tmpdir::TmpDir;
use hydo_engine_proto::{
    Answer, EngineMsg, HostCmd, HostMsg, Phase, Request, RunResult, SendAnswer, StopWhy,
};
use hydo_hvx::port::ChanPort;
use hydo_kvm::layout::*;
use hydo_kvm::script::{Op, Program, Script, ENTRY};
use hydo_kvm::serve::{run, KvmOptions, Mode, Start};
use hydo_schedule::Schedule;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

const TIMER_VECTOR: u8 = 0x30;

fn program(ticks: u64) -> Program {
    use Op::*;
    let mut ops = vec![
        Out(0x21, 1, 0xff),
        Out(0xa1, 1, 0xff),
        Out(0x20, 1, 0x11),
        Out(0x21, 1, 0x30),
        Out(0x21, 1, 0x04),
        Out(0x21, 1, 0x01),
        Out(0xa0, 1, 0x11),
        Out(0xa1, 1, 0x38),
        Out(0xa1, 1, 0x02),
        Out(0xa1, 1, 0x01),
        Out(0x21, 1, 0xfe), // IRQ 0 only
        Print(b"boot\n".to_vec()),
        RdMsr(0x1a0), // MISC_ENABLE: the model's value
        Out(PORT_TIMER, 4, 1_000_000),
        Sti,
        Hlt, // 15
        JmpIfCountBelow(ticks, 15),
        InPair(PORT_CLOCK),
        Print(b"HYDO-ORACLE: OK ticks\n".to_vec()),
        Cli,
        Hlt, // halted with interrupts off
    ];
    let handler = ops.len();
    ops.extend([
        Inc,
        Print(b"tick\n".to_vec()),
        Out(0x20, 1, 0x60), // specific EOI, line 0
        Out(PORT_TIMER, 4, 1_000_000),
        Iret,
    ]);
    Program {
        ops,
        handlers: HashMap::from([(TIMER_VECTOR, handler)]),
    }
}

/// A new folder for one engine: its kernel, its initrd and its output. The name is the process
/// and a count, so two engines of this test program never share a folder. The time was once part
/// of the name instead of the count. On macOS it has microseconds only, so two tests that started
/// an engine in the same microsecond got one folder. Each emptied and wrote it, and an engine
/// could read the initrd that the other test had just truncated: its RAM, and so its
/// fingerprint, differed (Milestone 416, tentative number).
fn engine_dir() -> TmpDir {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    TmpDir::fresh(std::env::temp_dir().join(format!("hydo-kvm-engine-{}-{n}", std::process::id())))
}

#[test]
fn engines_started_at_once_get_folders_of_their_own() {
    // eight tests that start 64 engines each at the same moment: 512 folders, all different
    let threads: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(|| (0..64).map(|_| engine_dir()).collect::<Vec<_>>()))
        .collect();
    let dirs: Vec<TmpDir> = threads
        .into_iter()
        .flat_map(|t| t.join().unwrap())
        .collect();
    let names: std::collections::HashSet<&std::path::Path> =
        dirs.iter().map(|d| d.path()).collect();
    assert_eq!(names.len(), 512);
}

struct Host {
    tx: Sender<HostMsg>,
    rx: Receiver<EngineMsg>,
    join: Option<std::thread::JoinHandle<i32>>,
    log: Vec<String>,
    /// The engine's folder (its kernel, initrd and output), removed when the host and every
    /// [`Out`] of it are dropped (Milestone 271: 22,000 of them were left).
    _dir: Arc<TmpDir>,
}

/// An engine's output directory; its folder stays while this or its [`Host`] is alive.
struct Out {
    path: std::path::PathBuf,
    _dir: Arc<TmpDir>,
}

impl std::ops::Deref for Out {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.path
    }
}

impl AsRef<std::path::Path> for Out {
    fn as_ref(&self) -> &std::path::Path {
        &self.path
    }
}

impl Host {
    fn start(mode: Mode, ticks: u64) -> Host {
        Host::start_program(mode, program(ticks))
    }

    fn start_program(mode: Mode, prog: Program) -> Host {
        Host::start_with(mode, prog, KvmOptions::default()).0
    }

    /// An engine with options `o`, and its output directory.
    fn start_with(mode: Mode, prog: Program, o: KvmOptions) -> (Host, Out) {
        Host::start_machine(mode, Script::new(prog), 1, o)
    }

    /// An engine of `vcpus` scripted vCPUs (`hv` has their programs), and its output directory.
    fn start_machine(mode: Mode, hv: Script, vcpus: usize, o: KvmOptions) -> (Host, Out) {
        Host::start_epoch(mode, hv, vcpus, o, None)
    }

    /// [`Host::start_machine`] for an image built at fingerprint epoch `epoch` (None: this
    /// hydo's).
    fn start_epoch(
        mode: Mode,
        hv: Script,
        vcpus: usize,
        o: KvmOptions,
        epoch: Option<u64>,
    ) -> (Host, Out) {
        Host::start_disk(mode, hv, vcpus, o, epoch, None)
    }

    /// [`Host::start_epoch`] with a disk of these bytes (None: no disk).
    fn start_disk(
        mode: Mode,
        hv: Script,
        vcpus: usize,
        o: KvmOptions,
        epoch: Option<u64>,
        disk: Option<&[u8]>,
    ) -> (Host, Out) {
        Host::start_full(mode, hv, vcpus, o, epoch, disk, Box::new(std::io::sink()))
    }

    /// [`Host::start_disk`] with the engine's diagnostic lines written to `diag`.
    fn start_full(
        mode: Mode,
        hv: Script,
        vcpus: usize,
        o: KvmOptions,
        epoch: Option<u64>,
        disk: Option<&[u8]>,
        diag: Box<dyn std::io::Write + Send>,
    ) -> (Host, Out) {
        let dir = Arc::new(engine_dir());
        let k = dir.join("bzImage-kvm");
        std::fs::write(&k, hydo_kvm::script::bzimage()).unwrap();
        let i = dir.join("initrd");
        std::fs::write(&i, b"initramfs").unwrap();
        let disk = disk.map(|b| {
            let p = dir.join("disk.img");
            std::fs::write(&p, b).unwrap();
            p
        });
        let start = Start {
            mode,
            kernel: k,
            initrd: i,
            disk,
            outdir: dir.join("out"),
            ram_mib: Some(256),
            image_epoch: epoch,
            vcpus,
        };
        let (htx, hrx) = channel();
        let (etx, erx) = channel();
        let hv = Box::new(hv);
        let out = start.outdir.clone();
        let join = std::thread::spawn(move || {
            run(start, &o, Box::new(ChanPort::new(hrx, etx)), diag, None, hv)
        });
        (
            Host {
                tx: htx,
                rx: erx,
                join: Some(join),
                log: Vec::new(),
                _dir: dir.clone(),
            },
            Out {
                path: out,
                _dir: dir,
            },
        )
    }

    fn recv(&mut self) -> EngineMsg {
        let m = self
            .rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the engine answers");
        self.log.push(m.line());
        m
    }

    fn cmd(&mut self, c: HostCmd) {
        self.log
            .push(format!("< {}", HostMsg::Cmd(c.clone()).line()));
        self.tx.send(HostMsg::Cmd(c)).unwrap();
    }

    fn answer(&mut self) -> Answer {
        loop {
            if let EngineMsg::Answer(a) = self.recv() {
                return a;
            }
        }
    }

    /// Serve one phase-tagged conversation: at every stop call `at_stop(n, phase, why)` for the
    /// commands, then CONT unless it ended; until a RESULT.
    fn drive(
        &mut self,
        mut at_stop: impl FnMut(&mut Host, u64, Phase, StopWhy) -> bool,
    ) -> RunResult {
        loop {
            match self.recv() {
                EngineMsg::Stop { stop, .. } => {
                    if !at_stop(self, stop.n, stop.phase, stop.why) {
                        self.cmd(HostCmd::Cont);
                    }
                }
                EngineMsg::Result(r) => return *r,
                _ => {}
            }
        }
    }

    fn snap(&mut self, name: &str) {
        self.cmd(HostCmd::Snap {
            name: name.into(),
            retype: false,
        });
        match self.answer() {
            Answer::Snap { name: n, .. } => assert_eq!(n, name),
            a => panic!("SNAP {name}: {a:?}"),
        }
    }

    fn quit(mut self) -> i32 {
        let _ = self.tx.send(HostMsg::Request(Request::Quit));
        self.join.take().unwrap().join().unwrap()
    }
}

fn sched(s: &str) -> Schedule {
    Schedule::parse(s).unwrap()
}

/// The boot conversation: S0 at the start stop, S1 at the third stop, then END.
fn boot(h: &mut Host) -> RunResult {
    h.drive(|h, n, phase, _| {
        assert_eq!(phase, Phase::Boot);
        if n == 1 {
            h.snap("S0");
        }
        if n == 3 {
            h.snap("S1");
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    })
}

/// A run's conversation: CONT at every stop, END at the guest's exit stop.
fn to_the_end(h: &mut Host) -> RunResult {
    h.drive(|h, _, _, why| {
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    })
}

#[test]
fn serve_runs_are_identical_and_equal_a_fresh_boot() {
    let mut h = Host::start(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        5,
    );
    let b = boot(&mut h);
    assert_eq!(b.tag, "boot");
    match h.recv() {
        EngineMsg::Ready(_) => {}
        m => panic!("READY expected: {}", m.line()),
    }
    let mut fps = Vec::new();
    for tag in ["r1", "r2"] {
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: tag.into(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        assert_eq!(r.tag, tag);
        assert_eq!(r.verdict, "HYDO-ORACLE: OK ticks", "{}", h.log.join("\n"));
        fps.push((r.fp.clone(), r.wfp.clone(), r.extras.clone()));
    }
    assert_eq!(fps[0], fps[1], "two runs from S1");
    assert_eq!(h.quit(), 0);

    // the same schedule from a fresh boot: the host's SNAP S1 starts the workload there
    let mut o = Host::start(Mode::One(sched("rb=4 | run")), 5);
    let r = o.drive(|h, n, phase, why| {
        if phase == Phase::Boot && n == 1 {
            h.snap("S0");
        }
        if phase == Phase::Boot && n == 3 {
            h.snap("S1");
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    assert_eq!(r.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!(
        (r.fp.clone(), r.wfp.clone()),
        (fps[0].0.clone(), fps[0].1.clone()),
        "a fresh boot's run equals a run from S1"
    );
    o.join.take().unwrap().join().unwrap();
}

/// S1 taken at boot stop `k` (S0 at the first), then the schedule: from the worker's S1 in a
/// fresh vCPU (serve, CTL) and from a fresh boot that goes on in the vCPU that took S1 (one).
fn s1_and_fresh_at(k: u64, s: &str) -> (RunResult, RunResult, String) {
    let mut h = Host::start(
        Mode::Serve {
            boot: Some(sched(s)),
        },
        5,
    );
    h.drive(|h, n, _, _| {
        if n == 1 {
            h.snap("S0");
        }
        if n == k {
            h.snap("S1");
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    h.recv(); // READY
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "w".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let w = to_the_end(&mut h);
    let wlog = h.log.join("\n");
    h.quit();
    let mut o = Host::start(Mode::One(sched(s)), 5);
    let f = o.drive(|h, n, phase, why| {
        if phase == Phase::Boot && n == 1 {
            h.snap("S0");
        }
        if phase == Phase::Boot && n == k {
            h.snap("S1");
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    o.join.take().unwrap().join().unwrap();
    let logs = format!("from S1:\n{wlog}\nfresh boot:\n{}", o.log.join("\n"));
    (w, f, logs)
}

#[test]
fn a_run_from_s1_equals_a_fresh_boot_wherever_s1_is_taken() {
    // with a stop at every exit, S1 lands on every kind of exit of the boot, among them the HLT
    // whose clock jump makes the timer's interrupt pending at the stop: the run that took S1
    // injects it at once (KVM said "ready" at that exit), and a run restored from S1 must too,
    // not ask for the window first (a fresh vCPU's kvm_run says 0 until its first KVM_RUN)
    for k in 2..=40 {
        let (w, f, logs) = s1_and_fresh_at(k, "rb=1 | run");
        assert_eq!(f.verdict, "HYDO-ORACLE: OK ticks");
        assert_eq!(
            (w.fp, w.wfp, w.extras),
            (f.fp, f.wfp, f.extras),
            "S1 at boot stop {k}: the run from S1 differs from the fresh boot\n{logs}"
        );
    }
}

#[test]
fn snap_and_resume_continue_the_same_run() {
    // a run with a SNAP in the middle, then a RESUME from it: the same fingerprint
    let mut h = Host::start(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        8,
    );
    boot(&mut h);
    h.recv(); // READY
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "a".into(),
        schedule: sched("rb=4 | run"),
    }))
    .unwrap();
    let a = h.drive(|h, n, _, why| {
        if n == 6 {
            h.snap("mid");
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    h.tx.send(HostMsg::Request(Request::Resume {
        tag: "b".into(),
        snapshot: "mid".into(),
    }))
    .unwrap();
    let b = to_the_end(&mut h);
    assert_eq!(a.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((a.fp, a.wfp), (b.fp, b.wfp), "{}", h.log.join("\n"));
    h.quit();
}

#[test]
fn the_clock_counts_exits_and_ticks_arrive_at_exits() {
    // more ticks: more exits, a later clock; and the console has one "tick" per interrupt
    let mut h = Host::start(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        3,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "t".into(),
        schedule: sched("rb=4 | run"),
    }))
    .unwrap();
    let mut events = Vec::new();
    let mut ats = Vec::new();
    loop {
        match h.recv() {
            EngineMsg::Event { event, .. } => events.push(String::from_utf8(event.text).unwrap()),
            EngineMsg::Stop { stop, .. } => {
                ats.push(stop.at);
                if stop.why == StopWhy::Exit {
                    h.cmd(HostCmd::End(None));
                } else {
                    h.cmd(HostCmd::Cont);
                }
            }
            EngineMsg::Result(_) => break,
            _ => {}
        }
    }
    assert_eq!(
        events.iter().filter(|e| *e == "tick").count(),
        3,
        "{events:?}"
    );
    assert!(ats.windows(2).all(|w| w[0] <= w[1]), "{ats:?}");
    // a cadence of 4 exits: consecutive cadence stops are 4 exits apart or more
    h.quit();
}

#[test]
fn typed_input_is_reported_and_hashed() {
    // a SEND at a stop is typed at once (at <= now) and counted in the RESULT's typed=/inh=
    let mut h = Host::start(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        2,
    );
    boot(&mut h);
    h.recv();
    let mut inh = Vec::new();
    for tag in ["s1", "s2"] {
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: tag.into(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let mut sent = false;
        let r = h.drive(|h, _, _, why| {
            if !sent {
                sent = true;
                h.cmd(HostCmd::Send {
                    at: 0,
                    bytes: b"hello\n".to_vec(),
                });
                match h.answer() {
                    Answer::Send(_) => {}
                    a => panic!("{a:?}"),
                }
            }
            if why == StopWhy::Exit {
                h.cmd(HostCmd::End(None));
                return true;
            }
            false
        });
        let ex: HashMap<_, _> = r.extras.iter().cloned().collect();
        assert_eq!(ex.get("typed").map(String::as_str), Some("1"));
        inh.push(ex.get("inh").cloned().unwrap());
    }
    assert_eq!(inh[0], inh[1]);
    h.quit();
}

/// A guest that reads `n` bytes from the serial input (an empty receive register reads 0),
/// then prints its verdict and halts.
fn reader_program(n: u64) -> Program {
    use Op::*;
    Program {
        ops: vec![
            Print(b"boot\n".to_vec()),
            In(hydo_kvm::uart::BASE, 1), // 1
            JmpIfBelow(1, 1),            // nothing there yet
            Inc,
            JmpIfCountBelow(n, 1),
            Print(b"HYDO-ORACLE: OK read\n".to_vec()),
            Cli,
            Hlt,
        ],
        handlers: HashMap::new(),
    }
}

#[test]
fn sends_wait_for_room_in_the_receive_queue() {
    // open item 82: three sends of 3,000 bytes at one stop, more than the 4,096-byte receive
    // queue holds. The first is typed at once; the others wait until the guest has read enough,
    // and every byte reaches the guest (before, the bytes that did not fit were dropped and the
    // guest never read its 9,000).
    let mut h = Host::start_program(
        Mode::Serve {
            boot: Some(sched("rb=64 | run")),
        },
        reader_program(9000),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "big".into(),
        schedule: sched("rb=64 | run"),
    }))
    .unwrap();
    let mut answers = Vec::new();
    let r = h.drive(|h, _, _, why| {
        if answers.is_empty() {
            for c in [b'a', b'b', b'c'] {
                h.cmd(HostCmd::Send {
                    at: 0,
                    bytes: vec![c; 3000],
                });
                match h.answer() {
                    Answer::Send(a) => answers.push(a),
                    a => panic!("{a:?}"),
                }
            }
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    assert!(
        matches!(answers[0], SendAnswer::Typed { id: 1, .. }),
        "{answers:?}"
    );
    assert!(
        answers[1..]
            .iter()
            .all(|a| matches!(a, SendAnswer::Queued { .. })),
        "{answers:?}"
    );
    assert_eq!(r.verdict, "HYDO-ORACLE: OK read", "{:?}", h.log);
    let ex: HashMap<_, _> = r.extras.iter().cloned().collect();
    assert_eq!(ex.get("typed").map(String::as_str), Some("3"));
    // each queued send was reported when it was typed, in order
    let sent: Vec<String> = h
        .log
        .iter()
        .filter(|l| l.starts_with("SENT big"))
        .cloned()
        .collect();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent[0].contains("id=2") && sent[1].contains("id=3"),
        "{sent:?}"
    );
    h.quit();
}

#[test]
fn a_run_holds_more_than_1024_sends() {
    // open item 83: a run held at most 1,024 sends; a slow workload sends more
    let n = 3000;
    let mut h = Host::start_program(
        Mode::Serve {
            boot: Some(sched("rb=64 | run")),
        },
        reader_program(n),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "many".into(),
        schedule: sched("rb=64 | run"),
    }))
    .unwrap();
    let mut sent = 0;
    let r = h.drive(|h, _, _, why| {
        // a few hundred sends of one byte at each stop, each acknowledged at the next stop
        let first = sent + 1;
        while sent < n && sent + 1 - first < 400 {
            h.cmd(HostCmd::Send {
                at: 0,
                bytes: vec![b'x'],
            });
            match h.answer() {
                Answer::Send(_) => sent += 1,
                a => panic!("send {}: {a:?}", sent + 1),
            }
        }
        for id in first..=sent {
            h.cmd(HostCmd::Ack(id));
            assert!(matches!(h.answer(), Answer::Ack(_)));
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    assert_eq!(r.verdict, "HYDO-ORACLE: OK read");
    let ex: HashMap<_, _> = r.extras.iter().cloned().collect();
    assert_eq!(ex.get("typed").map(String::as_str), Some("3000"));
    assert!(
        hydo_engine_proto::too_many_sends(hydo_engine_proto::MAX_SENDS)
            .starts_with("send more than 65536 sends in one run")
    );
    h.quit();
}

#[test]
fn hvx_only_tokens_are_refused() {
    let mut h = Host::start(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        1,
    );
    boot(&mut h);
    h.recv();
    for s in ["disk=cut cf=3 rb=4 | run", "pp=5 rb=4 | run"] {
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "x".into(),
            schedule: sched(s),
        }))
        .unwrap();
        let r = h.drive(|_, _, _, _| false);
        assert!(
            r.verdict.starts_with("UNSUPPORTED on kvm"),
            "{s}: {}",
            r.verdict
        );
    }
    h.quit();
}

/// The guest of `program` with its idle HLT replaced by an exit-free spin on the tick counter
/// (the counter is the handler's: an exact-repeat loop that only an interrupt ends, as the
/// mysqld loop of docs/design/kvm-engine.md).
fn spin_program(ticks: u64) -> Program {
    let mut p = program(ticks);
    p.ops[15] = Op::JmpIfCountBelow(ticks, 15);
    p.ops[16] = Op::Jmp(17);
    p
}

#[test]
fn an_exit_free_spin_is_resolved_and_the_run_stays_deterministic() {
    let mut fps = Vec::new();
    for tag in ["p1", "p2"] {
        let mut h = Host::start_program(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            spin_program(4),
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: tag.into(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        assert_eq!(r.verdict, "HYDO-ORACLE: OK ticks", "{}", h.log.join("\n"));
        fps.push((r.fp, r.wfp));
        h.quit();
    }
    assert_eq!(fps[0], fps[1]);
}

/// A guest that waits for its timer in a counter loop (`while (rax < 0x10000) rbx++`, the
/// counter feeding nothing else): the register state never repeats, so only the rewind mode
/// resolves it. The handler sets rax (an unknown port reads all ones) and the loop ends.
fn counter_program() -> Program {
    use Op::*;
    let mut ops = program(1).ops[..11].to_vec();
    ops.extend([
        Print(b"boot\n".to_vec()),
        RdMsr(0x1a0), // rax: the model's MISC_ENABLE, below 0x10000
        Out(PORT_TIMER, 4, 1_000_000),
        Sti,
        Inc, // 15: the counter loop
        JmpIfBelow(0x10000, 15),
        InPair(PORT_CLOCK),
        Print(b"HYDO-ORACLE: OK counted\n".to_vec()),
        Cli,
        Hlt,
    ]);
    let handler = ops.len();
    ops.extend([
        In(0x5f8, 4),
        Print(b"tick\n".to_vec()),
        Out(0x20, 1, 0x60),
        Iret,
    ]);
    Program {
        ops,
        handlers: HashMap::from([(TIMER_VECTOR, handler)]),
    }
}

/// One run of `prog` from S1 with each schedule, each from its own engine: the results (the
/// host ends a run at the guest's exit stop; `cont`: it says CONT there, so a guest that stopped
/// gives the engine's own verdict).
fn runs_of(prog: &Program, schedules: &[&str]) -> Vec<RunResult> {
    runs_of_with(prog, schedules, false)
}

fn runs_of_with(prog: &Program, schedules: &[&str], cont: bool) -> Vec<RunResult> {
    runs_of_epoch(prog, schedules, cont, None)
}

/// [`runs_of_with`] for an image built at fingerprint epoch `epoch` (None: this hydo's).
fn runs_of_epoch(
    prog: &Program,
    schedules: &[&str],
    cont: bool,
    epoch: Option<u64>,
) -> Vec<RunResult> {
    schedules
        .iter()
        .map(|s| {
            let (mut h, _) = Host::start_epoch(
                Mode::Serve {
                    boot: Some(sched("rb=4 | run")),
                },
                Script::new(prog.clone()),
                1,
                KvmOptions::default(),
                epoch,
            );
            boot(&mut h);
            h.recv();
            h.tx.send(HostMsg::Request(Request::Ctl {
                tag: "c".into(),
                schedule: sched(s),
            }))
            .unwrap();
            let r = if cont {
                h.drive(|_, _, _, _| false)
            } else {
                to_the_end(&mut h)
            };
            h.quit();
            r
        })
        .collect()
}

/// The engine's diagnostic lines, shared with the test that reads them.
#[derive(Clone, Default)]
struct DiagLines(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for DiagLines {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl DiagLines {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

#[test]
fn a_loop_the_observer_cannot_prove_still_ends_as_a_spin_in_time() {
    // Milestone 265: the SPIN limit counts the guest's own running, not the observer's looks;
    // a loop whose counter decides its branch is neither a cycle nor a counter loop.
    // Milestone 421: "in time" is counted in the engine's own checks, not in host time. The
    // engine checks both limits at each kick of the stretch without exits. With the host-time
    // limit (SPIN_WALL) the SPIN came at the fourth or fifth kick on the bare-metal machine;
    // without it, after 16 to 22 kicks and 8 s, as the looks took most of the time. A loaded
    // host makes the looks slower, so fewer kicks come before the host-time limit. The host
    // time of the whole run grows with the load: on an overloaded Mac it took 6.5 s to 7.7 s,
    // although the stretch ended at its limit.
    let mut p = counter_program();
    p.ops[16] = Op::JmpIfCountBelow(u64::MAX, 15);
    let spin = 0.5;
    let o = KvmOptions {
        spin_secs: Some(spin.to_string()),
        // the line of the stretch (HYDO_KVM_GAPS), with its kicks
        gaps: Some((spin / 2.0).to_string()),
        ..KvmOptions::default()
    };
    let diag = DiagLines::default();
    let (mut h, _) = Host::start_full(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        Script::new(p),
        1,
        o,
        None,
        None,
        Box::new(diag.clone()),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched("rb=4 | run"),
    }))
    .unwrap();
    let r = h.drive(|_, _, _, _| false);
    h.quit();
    // Milestone 449: no loop proven, so the words that the host does not run again
    assert_eq!(
        r.verdict,
        format!("ERROR workload: {}", hydo_engine_proto::SPIN_WORDS)
    );
    let text = diag.text();
    let line_of = |what: &str| {
        text.lines()
            .find(|l| l.contains(what))
            .unwrap_or_else(|| panic!("no line with {what:?} in the engine's output:\n{text}"))
            .to_string()
    };
    let num = |line: &str, after: &str| -> f64 {
        let rest = &line[line.find(after).unwrap() + after.len()..];
        let w = rest.split_whitespace().next().unwrap();
        w.trim_end_matches([',', ';']).parse().unwrap()
    };
    // "no VM exit for <free> s of the guest's own running (<wall> s of host time)"
    let spin_line = line_of("hydo-kvm: SPIN: no VM exit for ");
    let (free, wall) = (
        num(&spin_line, "no VM exit for "),
        num(&spin_line, "own running ("),
    );
    // "gap <wall> s at exit <n> (SPIN) ...: run <s> s, obs <s> s in <n> looks, ..., kicks <n>"
    let gap_line = line_of("(SPIN) rip");
    let kicks = num(&gap_line, "kicks ");
    eprintln!("{spin_line}\n{gap_line}");
    // the SPIN came after one of the limits (the line has two decimals: 0.005 s of rounding)
    let wall_limit = hydo_kvm::vmm::SPIN_WALL * spin;
    assert!(
        free >= spin - 0.005 || wall >= wall_limit - 0.005,
        "the SPIN came before either limit: {spin_line}"
    );
    // ... and in time: within 10 of the engine's checks, or at the host-time limit. A GitHub
    // runner's nested KVM kicked 58 times in the 1.5 s of host time, because the guest ran only
    // 0.02 s of it, and the SPIN came at 1.52 s, at the first check after the limit.
    assert!(
        kicks <= 10.0 || wall <= wall_limit + spin / 2.0,
        "the SPIN came late, after {kicks} of the engine's checks: {spin_line}\n{gap_line}"
    );
}

/// Milestone 536 (tentative number): a guest whose run from S1 makes `before` exits and then one
/// long stretch without an exit that ends by itself (a loop of 60,000 passes on a counter, which
/// the observer cannot prove: one kick of the scripted vCPU), then its verdict. The boot's 8
/// exits put S1 at the third stop of `rb=4`.
fn long_stretch_program(before: usize) -> Program {
    use Op::*;
    let mut ops = vec![Out(0x80, 1, 0); 8 + before];
    let top = ops.len();
    ops.extend([
        Inc,
        JmpIfCountBelow(60_000, top),
        Print(b"HYDO-ORACLE: OK stretch\n".to_vec()),
        Cli,
        Hlt,
    ]);
    Program {
        ops,
        handlers: HashMap::new(),
    }
}

/// One run of [`long_stretch_program`] from S1 with the SPIN limit `spin`: the host waits
/// `wait` seconds after the boot (`at_stop` false) or at the run's first stop after its resume
/// (`at_stop` true, right before the stretch) before the run goes on.
fn run_after_host_time(spin: f64, wait: f64, at_stop: bool) -> (RunResult, String) {
    let o = KvmOptions {
        spin_secs: Some(spin.to_string()),
        ..KvmOptions::default()
    };
    let diag = DiagLines::default();
    let (mut h, _) = Host::start_full(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        Script::new(long_stretch_program(if at_stop { 4 } else { 0 })),
        1,
        o,
        None,
        None,
        Box::new(diag.clone()),
    );
    boot(&mut h);
    h.recv();
    let pause = std::time::Duration::from_secs_f64(wait);
    if !at_stop {
        std::thread::sleep(pause);
    }
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched("rb=4 | run"),
    }))
    .unwrap();
    let mut waited = false;
    let r = h.drive(|h, _, _, why| {
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        if at_stop && why != StopWhy::Resume && !waited {
            waited = true;
            std::thread::sleep(pause);
        }
        false
    });
    h.quit();
    (r, diag.text())
}

#[test]
fn the_hosts_own_time_is_not_the_guests_running() {
    // Milestone 536 (tentative number): the KVM engine ends a stretch without exits as a SPIN
    // after `spin` seconds of the guest's own running. The host's time after the boot (a
    // worker's wait for its next schedule) and at a stop (a snapshot's file) is not the
    // guest's. Before, the first kick of the next stretch counted it, and a run that took a
    // snapshot, or a worker's run from S1, could end as a SPIN where a fresh boot's run did not.
    let spin = 1.0;
    for at_stop in [false, true] {
        let (r, lines) = run_after_host_time(spin, 1.5 * spin, at_stop);
        assert_eq!(
            r.verdict, "HYDO-ORACLE: OK stretch",
            "at a stop: {at_stop}; the engine's lines:\n{lines}"
        );
    }
}

#[test]
fn a_counter_loop_is_a_spin_without_the_rewind_mode_and_resolved_with_it() {
    let p = counter_program();
    let spin = runs_of_with(&p, &["rb=4 | run"], true);
    // Milestone 449: the counter loop's own words, which the host runs again in the rewind mode
    assert_eq!(
        spin[0].verdict,
        format!("ERROR workload: {}", hydo_engine_proto::SPIN_COUNTER_WORDS)
    );
    let r = runs_of(
        &p,
        &[
            "spin=rewind rb=4 | run",
            "spin=rewind rb=4 | run",
            "spin=rewind rb=64 | run",
            "spin=rewind rb=64 | run",
        ],
    );
    for x in &r {
        assert_eq!(x.verdict, "HYDO-ORACLE: OK counted");
    }
    // the delivery point is the guest's: the same run whatever the cadence (rb=64 replays the
    // exits since the run's first checkpoint, rb=4 checkpoints at every stop)
    let key = |x: &RunResult| (x.fp.clone(), x.wfp.clone());
    assert_eq!(key(&r[0]), key(&r[1]));
    assert_eq!(key(&r[2]), key(&r[3]));
    assert_eq!(
        key(&r[0]),
        key(&r[2]),
        "the cadence does not move the delivery point"
    );
}

#[test]
fn the_rewind_mode_changes_nothing_without_a_counter_loop() {
    // a run that idles in HLT and a run with an exact-repeat spin: the same fingerprints, stops
    // and inh= with the mode on
    for p in [program(5), spin_program(4)] {
        let r = runs_of(&p, &["rb=4 | run", "spin=rewind rb=4 | run"]);
        assert!(
            r[0].verdict.starts_with("HYDO-ORACLE: OK"),
            "{}",
            r[0].verdict
        );
        assert_eq!(
            (&r[0].fp, &r[0].wfp, &r[0].verdict, &r[0].extras),
            (&r[1].fp, &r[1].wfp, &r[1].verdict, &r[1].extras)
        );
    }
}

#[test]
fn a_snap_in_the_rewind_mode_resumes_in_it() {
    let mut h = Host::start_program(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        counter_program(),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "a".into(),
        schedule: sched("spin=rewind rb=4 | run"),
    }))
    .unwrap();
    let a = h.drive(|h, n, _, why| {
        if n == 3 {
            h.snap("mid");
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    h.tx.send(HostMsg::Request(Request::Resume {
        tag: "b".into(),
        snapshot: "mid".into(),
    }))
    .unwrap();
    let b = to_the_end(&mut h);
    assert_eq!(a.verdict, "HYDO-ORACLE: OK counted", "{}", h.log.join("\n"));
    assert_eq!((a.fp, a.wfp), (b.fp, b.wfp), "{}", h.log.join("\n"));
    h.quit();
}

/// One run of `prog` from S1 with `s`, with or without the preemption records: the result and
/// the records file (None: not written).
fn run_recorded(prog: &Program, s: &str, record: bool) -> (RunResult, Option<String>) {
    let o = KvmOptions {
        preempt_record: record,
        ..KvmOptions::default()
    };
    let (mut h, out) = Host::start_with(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        prog.clone(),
        o,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let r = h.drive(|_, _, _, _| false);
    h.quit();
    (r, std::fs::read_to_string(out.join("c.preempt.jsonl")).ok())
}

/// A number field of a record line.
fn field(line: &str, k: &str) -> u64 {
    let at = line.find(&format!("\"{k}\":")).expect("the field") + k.len() + 3;
    line[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("a number")
}

#[test]
fn preemption_records_name_every_point_and_move_nothing() {
    // M208: HYDO_PREEMPT_RECORD reads registers only: the same run with and without it
    for (p, s, n) in [
        (
            program(40),
            "pct=ec699251106e8e0c pctn=12 pctk=400 rb=4 | run",
            12,
        ),
        // the rewind mode replays exits after a checkpoint: no point is recorded twice
        (
            counter_program(),
            "spin=rewind pct=5 pctn=8 pctk=300 rb=4 | run",
            8,
        ),
    ] {
        let (off, none) = run_recorded(&p, s, false);
        let (on, file) = run_recorded(&p, s, true);
        assert!(none.is_none(), "nothing written without the option");
        assert_eq!(
            (&off.fp, &off.wfp, &off.verdict, &off.extras),
            (&on.fp, &on.wfp, &on.verdict, &on.extras),
            "{s}"
        );
        let file = file.expect("the records");
        let recs: Vec<&str> = file.lines().collect();
        // every point the run reached (a point after the guest's end never fires)
        assert!(!recs.is_empty() && recs.len() <= n, "{s}: {file}");
        for (k, r) in recs.iter().enumerate() {
            assert!(r.starts_with("{\"v\":1,\"type\":\"preempt\""), "{r}");
            assert_eq!(field(r, "i"), k as u64, "{r}");
            assert!(r.contains("\"pc\":\"0x"), "{r}");
        }
        let exits: Vec<u64> = recs.iter().map(|r| field(r, "exit")).collect();
        assert!(exits.windows(2).all(|w| w[0] <= w[1]), "{exits:?}");
        // the points that moved the clock or found the timer due are the engine's pctf=
        let fired = recs
            .iter()
            .filter(|r| r.contains("\"result\":\"moved\"") || r.contains("\"result\":\"due\""))
            .count();
        let pctf = on
            .extras
            .iter()
            .find(|(k, _)| k == "pctf")
            .map(|(_, v)| v.parse::<usize>().unwrap());
        assert_eq!(pctf, Some(fired), "{s}: {file}");
    }
}

/// The one-vCPU fingerprints of the scripted guests, pinned before the work on several vCPUs
/// (docs/design/kvm-vcpus.md, "One vCPU stays exactly as it is"): a change that moves the
/// one-vCPU path fails here on any machine. Each line is a run's `fp`, `wfp`, extras (`stops=`,
/// `typed=`, `inh=`, `ctl=`, the tick-jitter and preemption-point counts) and verdict. An image
/// built at the fingerprint epoch 3 keeps these values; from epoch 4 RAM's tree hash
/// (Milestone 294) gives [`PINNED_ONE_VCPU_EPOCH_4`], with the same extras and verdicts, to the
/// epoch 8. From epoch 9 the portable form (Milestone 474) gives [`PINNED_ONE_VCPU_EPOCH_9`] on
/// every host, with the same extras and verdicts again. From epoch 10 (Milestone 522, tentative
/// number) the kernel command line's `norandmaps`, which guest RAM holds, gives
/// [`PINNED_ONE_VCPU_EPOCH_10`], with the same extras and verdicts again.
#[test]
fn one_vcpu_fingerprints_are_pinned() {
    // (name, guest, schedule, the host says CONT at the guest's exit stop: the engine's verdict)
    let cases: [(&str, Program, &str, bool); 6] = [
        ("idle", program(5), "rb=4 | run", false),
        (
            "jitter",
            program(40),
            "tj=1234 tjpm=1000 tjmax=300 rb=4 | run",
            false,
        ),
        (
            "preempt",
            program(40),
            "pct=5 pctn=8 pctk=300 rb=4 | run",
            false,
        ),
        ("cadence", program(5), "rb=64 | run", false),
        ("spin", spin_program(4), "rb=4 | run", false),
        (
            "counter",
            counter_program(),
            "spin=rewind rb=4 | run",
            false,
        ),
    ];
    for (epoch, pinned) in [
        (Some(3), &PINNED_ONE_VCPU),
        (Some(8), &PINNED_ONE_VCPU_EPOCH_4),
        (Some(9), &PINNED_ONE_VCPU_EPOCH_9),
        (None, &PINNED_ONE_VCPU_EPOCH_10),
    ] {
        let mut got = Vec::new();
        for (name, p, s, cont) in &cases {
            let r = &runs_of_epoch(p, &[s], *cont, epoch)[0];
            let extras: Vec<String> = r.extras.iter().map(|(k, v)| format!("{k}={v}")).collect();
            got.push(format!(
                "{name} fp={} wfp={} {} | {}",
                r.fp,
                r.wfp,
                extras.join(" "),
                r.verdict
            ));
        }
        assert_eq!(&got, pinned, "epoch {epoch:?}, got:\n{}", got.join("\n"));
    }
}

const PINNED_ONE_VCPU: [&str; 6] = [
    "idle fp=1be91463ed7b93ef wfp=8f02392fd574a1ea stops=22 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "jitter fp=f205c09b49407002 wfp=c02648c73673a250 tjk=0-12 tjn=11 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "preempt fp=0cf0417a1a2cf149 wfp=c7bdacf949b69bf6 pctf=0 pctw=354 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "cadence fp=1be91463ed7b93ef wfp=8f02392fd574a1ea stops=5 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "spin fp=2e8b92015190b56e wfp=1119861f7b2e16f4 stops=19 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "counter fp=3c94fb7ed9aacd9c wfp=cab9588566b03486 stops=14 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK counted",
];

const PINNED_ONE_VCPU_EPOCH_4: [&str; 6] = [
    "idle fp=42b53f2736033a72 wfp=dbe7e22d43054106 stops=22 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "jitter fp=5cbb27a10e2b5253 wfp=ab5216ae4d32771b tjk=0-12 tjn=11 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "preempt fp=e4a4c7aa1bf0dfc9 wfp=0e219a5ad875cd93 pctf=0 pctw=354 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "cadence fp=42b53f2736033a72 wfp=dbe7e22d43054106 stops=5 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "spin fp=c2a470f9378cd24e wfp=d29289b4daf5c2ff stops=19 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "counter fp=d7c3f6cb40302dbc wfp=83f01dcf0892092d stops=14 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK counted",
];

const PINNED_ONE_VCPU_EPOCH_9: [&str; 6] = [
    "idle fp=319505e53638197f wfp=c0c6b9dae147008f stops=22 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "jitter fp=43beca5eb97d9f0a wfp=fa93a75c1580f362 tjk=0-12 tjn=11 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "preempt fp=c1664304c0fd3aa0 wfp=3eaff29d2c9935c2 pctf=0 pctw=354 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "cadence fp=319505e53638197f wfp=c0c6b9dae147008f stops=5 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "spin fp=d34c81e6e255af50 wfp=3ed2a5fcffdb4bce stops=19 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "counter fp=59476e5291a65132 wfp=3289a87d25123f8c stops=14 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK counted",
];

const PINNED_ONE_VCPU_EPOCH_10: [&str; 6] = [
    "idle fp=94850c5b35dac694 wfp=8c6233a1c27547e9 stops=22 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "jitter fp=3febc5a13ba7fc10 wfp=11ab0546c4a4cb20 tjk=0-12 tjn=11 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "preempt fp=8d256d930ab23499 wfp=7c04e0387ab25380 pctf=0 pctw=354 stops=92 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "cadence fp=94850c5b35dac694 wfp=8c6233a1c27547e9 stops=5 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "spin fp=2a62bf6acc3e0e56 wfp=0c232c2ce1980afc stops=19 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK ticks",
    "counter fp=45332ebc9c284110 wfp=3746ad61cc56bd6a stops=14 typed=0 inh=0000000000000000 | HYDO-ORACLE: OK counted",
];

// ---------------- several vCPUs (docs/design/kvm-vcpus.md) ----------------

const IPI_VECTOR: u8 = 0x40;
const AP_TIMER_VECTOR: u8 = 0x41;
/// x2APIC MSRs the scripted guests write
const SVR: u32 = 0x80f;
const EOI: u32 = 0x80b;
const ICR: u32 = 0x830;
const LVT_TIMER: u32 = 0x832;
const TMICT: u32 = 0x838;
const TDCR: u32 = 0x83e;

/// vCPU 0 of the two-vCPU guest: it starts vCPU 1 with INIT and two STARTUPs (the second is
/// ignored), prints `a` `n` times, and waits in HLT for vCPU 1's IPI, whose handler prints the
/// verdict.
fn bsp_program(n: u64) -> Program {
    use Op::*;
    let ops = vec![
        WrMsr(SVR, 0x1ff),
        WrMsr(ICR, 0x1_0000_4500),
        WrMsr(ICR, 0x1_0000_0608),
        WrMsr(ICR, 0x1_0000_0608),
        Print(b"a".to_vec()), // 4
        Inc,
        JmpIfCountBelow(n, 4),
        Sti,
        Hlt, // 8
        Jmp(8),
        Print(b"HYDO-ORACLE: OK smp\n".to_vec()), // 10: the IPI's handler
        Cli,
        Hlt,
    ];
    Program {
        ops,
        handlers: HashMap::from([(IPI_VECTOR, 10)]),
    }
}

/// vCPU 1: from its STARTUP it prints `b` `n` times, arms its APIC timer and waits for it in
/// HLT; the timer's handler sends vCPU 0 the IPI and stops.
fn ap_program(n: u64) -> Program {
    use Op::*;
    let ops = vec![
        WrMsr(SVR, 0x1ff),
        Print(b"b".to_vec()), // 1
        Inc,
        JmpIfCountBelow(n, 1),
        WrMsr(LVT_TIMER, AP_TIMER_VECTOR as u64),
        WrMsr(TDCR, 0xb), // divide by 1: one count per nanosecond
        WrMsr(TMICT, 50_000),
        Sti,
        Hlt, // 8
        Jmp(8),
        WrMsr(EOI, 0), // 10: the timer's handler
        WrMsr(ICR, IPI_VECTOR as u64),
        Cli,
        Hlt,
    ];
    Program {
        ops,
        handlers: HashMap::from([(AP_TIMER_VECTOR, 10)]),
    }
}

fn two_vcpus() -> Script {
    let mut s = Script::new(bsp_program(12));
    s.aps = vec![Arc::new(ap_program(9))];
    s
}

/// Runs of the two-vCPU guest from S1 (taken at boot stop 3), one engine per schedule.
fn smp_runs(schedules: &[&str]) -> Vec<RunResult> {
    schedules
        .iter()
        .map(|s| {
            let (mut h, _) = Host::start_machine(
                Mode::Serve {
                    boot: Some(sched("rb=4 | run")),
                },
                two_vcpus(),
                2,
                KvmOptions::default(),
            );
            boot(&mut h);
            h.recv();
            h.tx.send(HostMsg::Request(Request::Ctl {
                tag: "c".into(),
                schedule: sched(s),
            }))
            .unwrap();
            let r = to_the_end(&mut h);
            h.quit();
            r
        })
        .collect()
}

fn extra(r: &RunResult, k: &str) -> Option<String> {
    r.extras
        .iter()
        .find(|(a, _)| a == k)
        .map(|(_, v)| v.clone())
}

#[test]
fn two_vcpus_start_by_ipi_interleave_by_turn_length_and_repeat() {
    let r = smp_runs(&[
        "rb=4 | run",
        "rb=4 | run",
        "rb=4 q=1 | run",
        "rb=4 q=1 | run",
        "rb=4 q=3 | run",
        "rb=4 q=7 qs=1f | run",
        "rb=4 q=7 qs=1f | run",
    ]);
    for (i, x) in r.iter().enumerate() {
        assert_eq!(x.verdict, "HYDO-ORACLE: OK smp", "run {i}: {}", x.line);
        assert!(extra(x, "qn").is_some(), "run {i}: qn= in {}", x.line);
    }
    let key = |x: &RunResult| (x.fp.clone(), x.wfp.clone(), x.extras.clone());
    assert_eq!(key(&r[0]), key(&r[1]), "the default turns, twice");
    assert_eq!(key(&r[2]), key(&r[3]), "q=1, twice");
    assert_eq!(key(&r[5]), key(&r[6]), "seeded turns, twice");
    // the turn length moves the interleaving: other fingerprints and turn counts
    assert_ne!(r[0].fp, r[2].fp);
    assert_ne!(r[2].fp, r[4].fp);
    assert_ne!(extra(&r[0], "qn"), extra(&r[2], "qn"));
    let qn = |x: &RunResult| extra(x, "qn").unwrap().parse::<u64>().unwrap();
    assert!(qn(&r[2]) > qn(&r[4]), "q=1 takes more turns than q=3");
}

/// Milestone 464 (tentative number): both vCPUs wait in exit-free loops that only their own
/// APIC timer's interrupt ends. vCPU 0 starts vCPU 1, arms its timer and spins; vCPU 1 arms a
/// later timer and spins too. Each look of the spin observer proves a cycle, and another vCPU is
/// runnable, so before the parking rule each turn ended at a proven cycle without a clock jump,
/// and the two vCPUs took turns forever while the clock stood still (the stack's `mysqld
/// --initialize` on 2 and 4 vCPUs). With the rule, once every vCPU that can run spins in a cycle
/// over memory no vCPU changed since, the clock jumps to the next event, as at one vCPU's idle.
fn parked_bsp() -> Program {
    use Op::*;
    let ops = vec![
        WrMsr(SVR, 0x1ff),
        WrMsr(ICR, 0x1_0000_4500),
        WrMsr(ICR, 0x1_0000_0608),
        WrMsr(LVT_TIMER, AP_TIMER_VECTOR as u64),
        WrMsr(TDCR, 0xb),
        WrMsr(TMICT, 50_000),
        Sti,
        JmpIfCountBelow(1, 7), // 7: the spin, until the timer's handler counts
        Print(b"HYDO-ORACLE: OK parked\n".to_vec()),
        Cli,
        Hlt,
        WrMsr(EOI, 0), // 11: the timer's handler
        Inc,
        Iret,
    ];
    Program {
        ops,
        handlers: HashMap::from([(AP_TIMER_VECTOR, 11)]),
    }
}

fn parked_ap() -> Program {
    use Op::*;
    let ops = vec![
        WrMsr(SVR, 0x1ff),
        WrMsr(LVT_TIMER, AP_TIMER_VECTOR as u64),
        WrMsr(TDCR, 0xb),
        WrMsr(TMICT, 90_000),
        Sti,
        JmpIfCountBelow(1, 5), // 5: the spin
        Cli,
        Hlt,
        WrMsr(EOI, 0), // 8: the timer's handler
        Inc,
        Iret,
    ];
    Program {
        ops,
        handlers: HashMap::from([(AP_TIMER_VECTOR, 8)]),
    }
}

#[test]
fn two_vcpus_that_both_spin_get_the_clock_s_next_event() {
    let mut out = Vec::new();
    for _ in 0..2 {
        let mut m = Script::new(parked_bsp());
        m.aps = vec![Arc::new(parked_ap())];
        let (mut h, _) = Host::start_machine(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            m,
            2,
            KvmOptions::default(),
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "c".into(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        assert_eq!(r.verdict, "HYDO-ORACLE: OK parked", "{}", h.log.join("\n"));
        out.push((r.fp, r.wfp, r.extras));
        h.quit();
    }
    assert_eq!(out[0], out[1], "the same run twice");
}

/// The two-vCPU guest with S1 at boot stop `k`: from the worker's S1, and from a fresh boot.
fn smp_s1_and_fresh_at(k: u64, s: &str) -> (RunResult, RunResult, String) {
    smp_s1_and_fresh_on(two_vcpus(), k, s)
}

/// [`smp_s1_and_fresh_at`] on the scripted machine `m`.
fn smp_s1_and_fresh_on(m: Script, k: u64, s: &str) -> (RunResult, RunResult, String) {
    let quirk = m.load_quirk;
    let (mut h, _) = Host::start_machine(
        Mode::Serve {
            boot: Some(sched(s)),
        },
        m,
        2,
        KvmOptions::default(),
    );
    h.drive(|h, n, _, _| {
        if n == 1 {
            h.snap("S0");
        }
        if n == k {
            h.snap("S1");
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "w".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let w = to_the_end(&mut h);
    let wlog = h.log.join("\n");
    h.quit();
    let mut fresh = two_vcpus();
    fresh.load_quirk = quirk;
    let (mut o, _) = Host::start_machine(Mode::One(sched(s)), fresh, 2, KvmOptions::default());
    let f = o.drive(|h, n, phase, why| {
        if phase == Phase::Boot && n == 1 {
            h.snap("S0");
        }
        if phase == Phase::Boot && n == k {
            h.snap("S1");
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    o.join.take().unwrap().join().unwrap();
    let logs = format!("from S1:\n{wlog}\nfresh boot:\n{}", o.log.join("\n"));
    (w, f, logs)
}

#[test]
fn two_vcpus_a_run_from_s1_equals_a_fresh_boot_wherever_s1_is_taken() {
    // S1 on every exit of the boot: before vCPU 1 starts, between INIT and STARTUP, in either
    // vCPU's turn, and on a HLT; the snapshot keeps both vCPUs, their APICs and the scheduler
    // (from stop 36 on the guest has printed its verdict in the boot, before S1)
    for k in 2..=40 {
        let (w, f, logs) = smp_s1_and_fresh_at(k, "rb=1 q=2 | run");
        if k < 36 {
            assert_eq!(
                f.verdict, "HYDO-ORACLE: OK smp",
                "S1 at boot stop {k}\n{logs}"
            );
        }
        assert_eq!(
            (w.fp, w.wfp, w.extras),
            (f.fp, f.wfp, f.extras),
            "S1 at boot stop {k}\n{logs}"
        );
    }
}

/// A host whose KVM changes a vCPU's state in a load (Milestone 227: on an Intel host a run from
/// the worker's S1 ended with another fingerprint than the fresh boot's, with the same verdict,
/// turns and control transcript). With several vCPUs the machine that takes a snapshot goes on
/// in a fresh VM with the snapshot's states loaded, as a run restored from it does, so the two
/// still give one fingerprint.
#[test]
fn two_vcpus_a_run_from_s1_equals_a_fresh_boot_when_a_load_changes_the_state() {
    for k in [2, 9, 17, 30] {
        let mut m = two_vcpus();
        m.load_quirk = true;
        let (w, f, logs) = smp_s1_and_fresh_on(m, k, "rb=1 q=2 | run");
        assert_eq!(
            f.verdict, "HYDO-ORACLE: OK smp",
            "S1 at boot stop {k}\n{logs}"
        );
        assert_eq!(
            (w.fp, w.wfp, w.extras),
            (f.fp, f.wfp, f.extras),
            "S1 at boot stop {k}\n{logs}"
        );
    }
}

#[test]
fn two_vcpus_refuse_tick_jitter_and_one_vcpu_refuses_turns() {
    let r = smp_runs(&["tj=5 tjpm=1000 rb=4 | run", "rb=4 qb=8:2:100 | run"]);
    for x in &r {
        assert!(x.verdict.starts_with("UNSUPPORTED on kvm"), "{}", x.line);
    }
    let one = runs_of_with(&program(5), &["rb=4 q=7 | run"], true);
    assert!(
        one[0].verdict.starts_with("UNSUPPORTED on kvm"),
        "{}",
        one[0].line
    );
}

/// One run of `s` from S1 on the scripted machine `m`, for an image of fingerprint epoch
/// `epoch`, with `vcpus` vCPUs.
fn run_on(m: Script, vcpus: usize, epoch: Option<u64>, s: &str) -> RunResult {
    let (mut h, _) = Host::start_epoch(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        m,
        vcpus,
        KvmOptions::default(),
        epoch,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let r = to_the_end(&mut h);
    h.quit();
    r
}

/// Open item 102 (Milestone 252): on Intel hosts KVM reads DR6 back from the hardware, whose
/// bits 11 and 16 depend on the CPU model. From fingerprint epoch 3 on they leave the
/// fingerprint, so hosts that differ only there give one fingerprint; an image built before
/// keeps them, and the AMD form (both bits set) gives its value at every epoch.
#[test]
fn the_hosts_dr6_bits_leave_the_fingerprint_from_epoch_3() {
    let hosts = [0xffff_0ff0u64, 0xfffe_07f0, 0xfffe_0ff0, 0xffff_07f0];
    for (vcpus, s) in [(1, "rb=4 | run"), (2, "rb=1 q=2 | run")] {
        let fp = |dr6: u64, epoch: Option<u64>| {
            let mut m = if vcpus == 1 {
                Script::new(program(5))
            } else {
                two_vcpus()
            };
            m.host_dr6 = Some(dr6);
            run_on(m, vcpus, epoch, s)
        };
        for epoch in [None, Some(3)] {
            let r: Vec<RunResult> = hosts.iter().map(|&d| fp(d, epoch)).collect();
            for (x, d) in r.iter().zip(hosts) {
                assert_eq!(
                    (&x.fp, &x.wfp, &x.verdict),
                    (&r[0].fp, &r[0].wfp, &r[0].verdict),
                    "{vcpus} vCPUs, epoch {epoch:?}, DR6 {d:#x}"
                );
            }
        }
        let old: Vec<RunResult> = hosts.iter().map(|&d| fp(d, Some(2))).collect();
        let fps: std::collections::HashSet<&String> = old.iter().map(|x| &x.fp).collect();
        assert_eq!(
            fps.len(),
            hosts.len(),
            "{vcpus} vCPUs: epoch 2 keeps the host's bits"
        );
        assert_eq!(
            old[0].fp,
            fp(hosts[0], Some(3)).fp,
            "{vcpus} vCPUs: the AMD form"
        );
    }
}

/// Milestone 457 (tentative number): an AMD and an Intel host write their own MXCSR_MASK, FIP and
/// hidden segment parts into the guest's state and RAM. The host's form of the fingerprint
/// differs between them; the portable form (HYDO_KVM_PORTABLE_FP) is one value on both, for
/// every DR6 and at every epoch, and it never equals the host's form.
#[test]
fn portable_fingerprints_are_one_value_on_amd_and_intel_hosts() {
    use hydo_kvm::portable::{MASK_AMD, MASK_INTEL};
    let run = |mask: u32, dr6: u64, portable: bool, epoch: Option<u64>, vcpus: usize| {
        let mut m = if vcpus == 1 {
            Script::new(program(5))
        } else {
            two_vcpus()
        };
        m.host_dr6 = Some(dr6);
        m.host_fpu = Some(mask);
        let o = KvmOptions {
            portable_fp: Some(portable),
            ..KvmOptions::default()
        };
        let s = if vcpus == 1 {
            "rb=4 | run"
        } else {
            "rb=1 q=2 | run"
        };
        let (mut h, _) = Host::start_epoch(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            m,
            vcpus,
            o,
            epoch,
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "p".into(),
            schedule: sched(s),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        h.quit();
        r
    };
    let (amd, intel) = ((MASK_AMD, 0xffff_0ff0u64), (MASK_INTEL, 0xfffe_07f0u64));
    for vcpus in [1, 2] {
        for epoch in [None, Some(2)] {
            let ha = run(amd.0, amd.1, false, epoch, vcpus);
            let hi = run(intel.0, intel.1, false, epoch, vcpus);
            assert_ne!(
                ha.fp, hi.fp,
                "{vcpus} vCPUs, epoch {epoch:?}: the host's form"
            );
            let pa = run(amd.0, amd.1, true, epoch, vcpus);
            let pi = run(intel.0, intel.1, true, epoch, vcpus);
            assert_eq!(
                (&pa.fp, &pa.wfp, &pa.verdict),
                (&pi.fp, &pi.wfp, &pi.verdict),
                "{vcpus} vCPUs, epoch {epoch:?}: the portable form"
            );
            assert_eq!(pa.verdict, ha.verdict);
            assert_ne!(pa.fp, ha.fp, "the portable form never equals the host's");
            // twice the same
            assert_eq!(run(intel.0, intel.1, true, epoch, vcpus).fp, pi.fp);
        }
    }
}

/// Milestone 474 (tentative number): an image of the fingerprint epoch 9 or later has the portable
/// fingerprint without HYDO_KVM_PORTABLE_FP, one value on AMD and Intel hosts; `0` keeps the
/// host's form, which is then the value of an older epoch's image (the epoch 9 changes nothing else
/// on KVM). An image of the epoch 8 keeps the host's form by default.
#[test]
fn the_epoch_9_makes_the_portable_fingerprint_the_default() {
    use hydo_kvm::portable::{MASK_AMD, MASK_INTEL};
    let run_x = |mask: u32, dr6: u64, portable: Option<bool>, epoch: u64, extra: Option<&str>| {
        let mut m = Script::new(program(5));
        m.host_dr6 = Some(dr6);
        m.host_fpu = Some(mask);
        let o = KvmOptions {
            portable_fp: portable,
            cmdline_extra: extra.map(String::from),
            ..KvmOptions::default()
        };
        let (mut h, _) = Host::start_epoch(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            m,
            1,
            o,
            Some(epoch),
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "p".into(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        h.quit();
        r.fp
    };
    let run = |mask: u32, dr6: u64, portable: Option<bool>, epoch: u64| {
        run_x(mask, dr6, portable, epoch, None)
    };
    let (amd, intel) = ((MASK_AMD, 0xffff_0ff0u64), (MASK_INTEL, 0xfffe_07f0u64));
    let nine = run(amd.0, amd.1, None, 9);
    assert_eq!(nine, run(intel.0, intel.1, None, 9), "one value on both");
    assert_eq!(nine, run(amd.0, amd.1, Some(true), 9));
    assert_eq!(
        nine,
        run(intel.0, intel.1, Some(true), 8),
        "the portable form of the epoch 8"
    );
    let host8 = run(amd.0, amd.1, None, 8);
    assert_ne!(
        host8,
        run(intel.0, intel.1, None, 8),
        "the epoch 8: the host's form"
    );
    assert_ne!(nine, host8);
    assert_eq!(
        run(amd.0, amd.1, Some(false), 9),
        host8,
        "the opt-out: the host's form"
    );
    // a later epoch too; the epoch 10's kernel command line has `norandmaps` (Milestone 517,
    // tentative number), which the guest's memory holds
    assert_eq!(
        run(amd.0, amd.1, None, 10),
        run_x(amd.0, amd.1, None, 9, Some("norandmaps")),
        "a later epoch too"
    );
}

/// Milestone 538 (tentative number): what is left of an FXSAVE image whose MXCSR and MXCSR_MASK
/// a later write covered keeps Intel's FIP where AMD wrote zeros. An image of the fingerprint epoch
/// 10 reads its pointers as zeros, so the portable fingerprint is one value on both hosts; an
/// image of the epoch 9 keeps the view it was recorded with, where the two differ. A run without
/// such a block gives the same value at both epochs' views.
#[test]
fn the_epoch_10_reads_a_stale_fxsave_image_alike_on_amd_and_intel_hosts() {
    use hydo_kvm::portable::{MASK_AMD, MASK_INTEL};
    let run = |mask: u32, dr6: u64, stale: bool, epoch: u64| {
        let mut m = Script::new(program(5));
        m.host_dr6 = Some(dr6);
        m.host_fpu = Some(mask);
        m.host_stale = stale;
        let (mut h, _) = Host::start_epoch(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            m,
            1,
            KvmOptions::default(),
            Some(epoch),
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "p".into(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        h.quit();
        (r.fp, r.wfp)
    };
    let (amd, intel) = ((MASK_AMD, 0xffff_0ff0u64), (MASK_INTEL, 0xfffe_07f0u64));
    assert_ne!(
        run(amd.0, amd.1, true, 9),
        run(intel.0, intel.1, true, 9),
        "the epoch 9's view"
    );
    let ten = run(amd.0, amd.1, true, 10);
    assert_eq!(ten, run(intel.0, intel.1, true, 10), "the epoch 10's view");
    assert_eq!(ten, run(intel.0, intel.1, true, 10), "twice the same");
    // without the stale block both hosts agree at both epochs
    assert_eq!(run(amd.0, amd.1, false, 9), run(intel.0, intel.1, false, 9));
    assert_eq!(
        run(amd.0, amd.1, false, 10),
        run(intel.0, intel.1, false, 10)
    );
}

/// Milestone 460 (tentative number): a v3 guest's portable fingerprint is one value on hosts whose
/// cores track the x87 and SSE state otherwise (the XSTATE_BV that XSAVE writes, in the vCPU's
/// XSAVE image and in an XSAVE image in RAM whose header is in the page after its legacy area),
/// with one and two vCPUs. AVX's bit still counts.
#[test]
fn a_v3_guests_portable_fingerprints_are_one_value_on_cores_that_track_otherwise() {
    use hydo_kvm::portable::{MASK_AMD, MASK_INTEL};
    let run = |mask: u32, bv: u8, portable: bool, vcpus: usize| {
        let mut m = if vcpus == 1 {
            Script::new(program(5))
        } else {
            two_vcpus()
        };
        m.host_fpu = Some(mask);
        m.host_xinuse = Some(bv);
        let o = KvmOptions {
            portable_fp: Some(portable),
            ..KvmOptions::default()
        };
        let s = if vcpus == 1 {
            "rb=4 | run"
        } else {
            "rb=1 q=2 | run"
        };
        let (mut h, _) = Host::start_epoch(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            m,
            vcpus,
            o,
            None,
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "p".into(),
            schedule: sched(s),
        }))
        .unwrap();
        let r = to_the_end(&mut h);
        h.quit();
        r
    };
    for vcpus in [1, 2] {
        for (amd_bv, intel_bv) in [(3u8, 2u8), (7, 6)] {
            let ha = run(MASK_AMD, amd_bv, false, vcpus);
            let hi = run(MASK_INTEL, intel_bv, false, vcpus);
            assert_ne!(ha.fp, hi.fp, "{vcpus} vCPUs: the host's form");
            let pa = run(MASK_AMD, amd_bv, true, vcpus);
            let pi = run(MASK_INTEL, intel_bv, true, vcpus);
            assert_eq!(
                (&pa.fp, &pa.wfp, &pa.verdict),
                (&pi.fp, &pi.wfp, &pi.verdict),
                "{vcpus} vCPUs, XSTATE_BV {amd_bv:#x} and {intel_bv:#x}: the portable form"
            );
            assert_eq!(pa.verdict, ha.verdict);
        }
        // the AVX state in use or not is the guest's, and counts
        assert_ne!(
            run(MASK_INTEL, 3, true, vcpus).fp,
            run(MASK_INTEL, 7, true, vcpus).fp,
            "{vcpus} vCPUs: AVX's bit"
        );
    }
}

/// One run of the idle guest with a disk of these bytes, for an image of `epoch`.
fn run_with_disk(epoch: Option<u64>, disk: &[u8]) -> RunResult {
    let (mut h, _) = Host::start_disk(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        Script::new(program(5)),
        1,
        KvmOptions::default(),
        epoch,
        Some(disk),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "d".into(),
        schedule: sched("disk=none rb=4 | run"),
    }))
    .unwrap();
    let r = to_the_end(&mut h);
    h.quit();
    r
}

/// Milestone 290: from the fingerprint epoch 4 on the fingerprint hashes the disk by its tree of
/// block hashes (`hydo_hvm::disk`); an image built before keeps the byte-wise hash and its values.
/// Either way the fingerprint repeats, and one changed byte of the disk changes it.
#[test]
fn the_disk_is_in_the_fingerprint_by_its_tree_from_epoch_4() {
    // 3 MiB and a half block: two chunks of the tree, the second short
    let disk: Vec<u8> = (0..(3 << 20) + 2048).map(|i| (i * 7 % 251) as u8).collect();
    let mut flipped = disk.clone();
    flipped[(2 << 20) + 4096 * 5 + 17] ^= 0x10;
    // epoch 8: the last epoch of the host's form (from epoch 9 the portable form, Milestone 474,
    // hashes another prefix)
    let now = run_with_disk(Some(8), &disk);
    assert_eq!(now.verdict, "HYDO-ORACLE: OK ticks");
    let four = run_with_disk(Some(4), &disk);
    assert_eq!(
        (&four.fp, &four.wfp),
        (&now.fp, &now.wfp),
        "epochs 4 and 8 hash the disk alike"
    );
    let nine = run_with_disk(Some(9), &disk);
    assert_eq!(nine.verdict, now.verdict);
    assert_ne!(nine.fp, now.fp, "epoch 9's portable form");
    let again = run_with_disk(Some(8), &disk);
    assert_eq!((&again.fp, &again.wfp), (&now.fp, &now.wfp), "two runs");
    let three = run_with_disk(Some(3), &disk);
    assert_eq!(three.verdict, now.verdict);
    assert_ne!(three.fp, now.fp, "epoch 3 keeps the byte-wise hash");
    // the values: epoch 3's is the one the byte-wise hash gave before Milestone 290; epoch 4's
    // also hashes RAM by its tree (Milestone 294)
    assert_eq!(
        [three.fp.as_str(), now.fp.as_str()],
        PINNED_DISK,
        "got epoch 3 {}, epoch 4 {}",
        three.fp,
        now.fp
    );
    let f4 = run_with_disk(Some(8), &flipped);
    let f3 = run_with_disk(Some(3), &flipped);
    assert_ne!(f4.fp, now.fp, "a changed byte at epoch 4");
    assert_ne!(
        f4.wfp, now.wfp,
        "a changed byte at epoch 4, the workload's fingerprint"
    );
    assert_ne!(f3.fp, three.fp, "a changed byte at epoch 3");
}

/// [epoch 3, epoch 4] fingerprints of `the_disk_is_in_the_fingerprint_by_its_tree_from_epoch_4`.
const PINNED_DISK: [&str; 2] = ["b997a5136b93d1cc", "06a9cfc91b586e50"];

/// A plan of one function of the scripted guest (Milestone 255): its "entry" is the timer
/// handler's first operation, and the entry reads the tick counter (rbx). The scripted guest has
/// no page tables, so the plan names no code bytes and no return reads.
fn handler_plan(dir: &std::path::Path) -> std::path::PathBuf {
    use hydo_contracts::plan::*;
    let prog = program(6);
    let handler = prog.handlers[&TIMER_VECTOR] as u64;
    let plan = Plan {
        v: PLAN_V,
        kind: PLAN_TYPE.into(),
        programs: vec![Program {
            program: "/scripted".into(),
            sha256: String::new(),
            arch: "x86_64".into(),
            pie: false,
            head: String::new(),
            unchecked: vec![],
            calls: vec![],
            keeps: vec![],
            paths: vec![],
            path_pages: vec![],
            paths_without_code: 0,
            fn_places: Vec::new(),
            functions: vec![Function {
                id: 0,
                name: "tick".into(),
                file: "script".into(),
                line: 1,
                lang: Lang::C,
                entry: hydo_kvm::script::ENTRY + handler,
                code: String::new(),
                frame: Frame::Sp,
                at_entry: vec![Loc {
                    name: "ticks".into(),
                    base: Base::Reg(3),
                    size: 8,
                    ..Loc::default()
                }],
                at_return: vec![],
                clauses: vec![Clause {
                    kind: ClauseKind::Requires,
                    text: "ticks < 3".into(),
                    line: 1,
                    expr: Expr::Bin(
                        BinOp::Lt,
                        Box::new(Expr::In(0, Ty::U(8))),
                        Box::new(Expr::Int("3".into())),
                    ),
                }],
                inputs: vec![],
                values: vec![],
                ret_addr: None,
            }],
        }],
    };
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join("scripted.contracts.json");
    std::fs::write(&p, plan_text(&plan)).unwrap();
    p
}

fn run_contracts(s: &str, plan: Option<std::path::PathBuf>) -> (RunResult, Option<String>) {
    let o = KvmOptions {
        contracts: plan.map(|p| p.display().to_string()),
        ..KvmOptions::default()
    };
    let (mut h, out) = Host::start_with(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        program(6),
        o,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let r = to_the_end(&mut h);
    h.quit();
    (
        r,
        std::fs::read_to_string(out.join("c.contracts.jsonl")).ok(),
    )
}

/// Milestone 255: the function contracts' breakpoints stop the scripted vCPU at the handler, the
/// engine reads and records each call, and the run is the run without them: the same
/// fingerprints, verdict and clock. Without a plan nothing is written.
#[test]
fn contract_breakpoints_record_every_call_and_move_nothing() {
    use hydo_contracts::plan::Record;
    let dir = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-kvm-contracts-{}", std::process::id())),
    );
    for s in ["rb=4 | run", "pct=5 pctn=6 pctk=200 rb=4 | run"] {
        let (off, none) = run_contracts(s, None);
        let (on, recs) = run_contracts(s, Some(handler_plan(&dir)));
        assert!(none.is_none(), "{s}: nothing written without a plan");
        assert_eq!(
            (&off.fp, &off.wfp, &off.verdict, &off.extras),
            (&on.fp, &on.wfp, &on.verdict, &on.extras),
            "{s}"
        );
        let text = recs.expect("the records");
        let p = dir.join("c.contracts.jsonl");
        std::fs::write(&p, &text).unwrap();
        let (recs, end): (Vec<Record>, _) = hydo_contracts::plan::read_run(&p).unwrap();
        assert_eq!(
            (end.recorded, end.not_recorded),
            (recs.len() as u64, 0),
            "{s}"
        );
        assert!(
            text.ends_with(&format!(
                "{{\"end\":{{\"recorded\":{},\"not_recorded\":0}}}}\n",
                recs.len()
            )),
            "{s}: {text}"
        );
        // one call per tick of the run, the counter read at each entry, in order
        assert!(recs.len() > 1, "{s}: {text}");
        for w in recs.windows(2) {
            assert_eq!((w[1].f, w[1].at_entry.len()), (0, 1));
            assert!(w[1].at >= w[0].at, "{s}");
            assert_eq!(w[1].at_entry[0], w[0].at_entry[0].map(|v| v + 1), "{s}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 468 (tentative number): one run of `prog` from S1 with `schedule`. At the first stop
/// the host sends `send`, due `after` exits later. At every other stop it says CONT, and with
/// `quiet` it says QUIET first. The engine's lines of the run (without the answers to QUIET), the
/// reported stops, and the RESULT.
fn quiet_run(
    prog: &Program,
    schedule: &str,
    send: Option<(u64, &[u8])>,
    quiet: bool,
) -> (Vec<String>, u64, RunResult) {
    let mut h = Host::start_program(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        prog.clone(),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "q".into(),
        schedule: sched(schedule),
    }))
    .unwrap();
    let from = h.log.len();
    let mut stops = 0;
    let r = loop {
        match h.recv() {
            EngineMsg::Stop { stop, .. } => {
                stops += 1;
                if stops == 1 {
                    if let Some((after, bytes)) = send {
                        h.cmd(HostCmd::Send {
                            at: stop.at + after,
                            bytes: bytes.to_vec(),
                        });
                        match h.answer() {
                            Answer::Send(_) => {}
                            a => panic!("{a:?}"),
                        }
                    }
                }
                if stop.why == StopWhy::Exit {
                    h.cmd(HostCmd::End(None));
                    continue;
                }
                if quiet {
                    h.cmd(HostCmd::Quiet);
                    match h.answer() {
                        Answer::Quiet { at } => assert_eq!(at, stop.at),
                        a => panic!("QUIET: {a:?}"),
                    }
                }
                h.cmd(HostCmd::Cont);
            }
            EngineMsg::Result(r) => break *r,
            _ => {}
        }
    };
    // the RESULT's host seconds differ from run to run
    let lines = h.log[from..]
        .iter()
        .filter(|l| !l.starts_with("< ") && !l.starts_with("OK quiet"))
        .map(|l| {
            l.split(' ')
                .filter(|w| !w.starts_with("secs="))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    h.quit();
    (lines, stops, r)
}

#[test]
fn the_stops_skipped_after_quiet_change_no_line_and_no_result() {
    // Milestone 468 (tentative number): after QUIET the engine goes on at the cadence's stops
    // that bring no line and type no send, until its next reported stop. The run with QUIET at
    // every stop is the run with CONT alone, less exactly those stops: the same lines, the same
    // numbers and times of the reported stops, and the same RESULT (fingerprints, stops=,
    // typed=, inh=). A guest that prints at its ticks, one that waits for a send that is due
    // later, and a counter loop in the rewind mode.
    type Case = (Program, &'static str, Option<(u64, &'static [u8])>);
    let cases: [Case; 3] = [
        (program(6), "rb=4 | run", None),
        (
            reader_program(12),
            "rb=4 | run",
            Some((200, b"hello world\n")),
        ),
        (counter_program(), "spin=rewind rb=4 | run", None),
    ];
    for (prog, s, send) in cases {
        let (loud, loud_stops, lr) = quiet_run(&prog, s, send, false);
        let (quiet, quiet_stops, qr) = quiet_run(&prog, s, send, true);
        assert!(lr.verdict.starts_with("HYDO-ORACLE: OK"), "{s}: {loud:?}");
        assert_eq!(
            (&qr.fp, &qr.wfp, &qr.verdict, &qr.extras),
            (&lr.fp, &lr.wfp, &lr.verdict, &lr.extras),
            "{s}"
        );
        // the loud run less its cadence stops that came after nothing
        let mut want = Vec::new();
        let mut brought = false;
        for l in &loud {
            if l.starts_with("EVENT ") || l.starts_with("SENT ") {
                brought = true;
            }
            if l.starts_with("STOP ") {
                let skip = !brought && l.ends_with(" why=cadence");
                brought = false;
                if skip {
                    continue;
                }
            }
            want.push(l.clone());
        }
        assert_eq!(quiet, want, "{s}");
        // the send due later was typed at a stop of its own, which was reported
        if send.is_some() {
            assert!(quiet.iter().any(|l| l.starts_with("SENT ")), "{quiet:?}");
        }
        assert!(
            quiet_stops * 2 < loud_stops,
            "{s}: {quiet_stops} of {loud_stops} stops reported"
        );
    }
}

/// One run of `prog` from S1 with `s` and the options `o`: the result and how long the run took.
/// The host ends the run at the guest's exit stop (`end`), or says CONT there too, as the host
/// controller does, so that the engine gives its own verdict.
fn run_with(prog: &Program, s: &str, o: KvmOptions, end: bool) -> (RunResult, std::time::Duration) {
    let (mut h, _out) = Host::start_with(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        prog.clone(),
        o,
    );
    boot(&mut h);
    h.recv();
    let t0 = std::time::Instant::now();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let r = if end {
        to_the_end(&mut h)
    } else {
        h.drive(|_, _, _, _| false)
    };
    let took = t0.elapsed();
    h.quit();
    (r, took)
}

#[test]
fn a_phase_out_of_its_host_time_ends_as_a_timeout() {
    // Milestone 462 (tentative number): `HYDO_KVM_WALL_SECS` (`--run-limit`) ends a workload that
    // does not end, here a guest that waits for more ticks than it will ever get, after that
    // much host time. On one vCPU no turn made it slow, so the verdict is hvx's TIMEOUT.
    let o = KvmOptions {
        wall_secs: Some("1".into()),
        run_exits: Some("1000000000".into()),
        ..KvmOptions::default()
    };
    let (r, took) = run_with(&program(u64::MAX), "rb=4 | run", o, false);
    assert_eq!(r.verdict, "TIMEOUT workload");
    assert!(
        took >= std::time::Duration::from_secs(1) && took < std::time::Duration::from_secs(30),
        "{took:?}"
    );
    // a run that ends before the limit keeps its values
    let o = KvmOptions {
        wall_secs: Some("600".into()),
        ..KvmOptions::default()
    };
    let (on, _) = run_with(&program(6), "rb=4 | run", o, true);
    let (off, _) = run_with(&program(6), "rb=4 | run", KvmOptions::default(), true);
    assert_eq!(on.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!(
        (&on.fp, &on.wfp, &on.verdict),
        (&off.fp, &off.wfp, &off.verdict)
    );
}

/// Milestone 484 (tentative number): a guest that reads its clock forever. `cli`: with interrupts
/// off, so the armed timer's interrupt never reaches it; else with them on, so it takes its ticks.
fn clock_loop(cli: bool) -> Program {
    use Op::*;
    let mut ops = vec![
        Out(0x21, 1, 0xff),
        Out(0xa1, 1, 0xff),
        Out(0x20, 1, 0x11),
        Out(0x21, 1, 0x30),
        Out(0x21, 1, 0x04),
        Out(0x21, 1, 0x01),
        Out(0xa0, 1, 0x11),
        Out(0xa1, 1, 0x38),
        Out(0xa1, 1, 0x02),
        Out(0xa1, 1, 0x01),
        Out(0x21, 1, 0xfe), // IRQ 0 only
        Print(b"boot\n".to_vec()),
        Out(PORT_TIMER, 4, 1_000_000),
        if cli { Cli } else { Sti },
        InPair(PORT_CLOCK), // 14
        Jmp(14),
    ];
    let handler = ops.len();
    ops.extend([Inc, Out(0x20, 1, 0x60), Out(PORT_TIMER, 4, 1_000_000), Iret]);
    Program {
        ops,
        handlers: HashMap::from([(TIMER_VECTOR, handler)]),
    }
}

/// Milestone 484 (tentative number): a phase that uses up its exit budget says what the guest did
/// in its last exits. A guest with interrupts off that the armed timer's interrupt never reaches
/// is stuck (likely a hydo bug); one that takes its ticks is busy. The data line reads back, and
/// a run that ends inside its budget writes no line.
#[test]
fn a_used_up_exit_budget_says_whether_the_guest_was_stuck_or_busy() {
    use hydo_engine_proto::budget::{Class, Summary, BUSY_WORDS, STUCK_WORDS};
    for (cli, class, words) in [
        (true, Class::Stuck, STUCK_WORDS),
        (false, Class::Busy, BUSY_WORDS),
    ] {
        let o = KvmOptions {
            run_exits: Some("1000000".into()),
            ..KvmOptions::default()
        };
        let diag = DiagLines::default();
        let (mut h, _) = Host::start_full(
            Mode::Serve {
                boot: Some(sched("rb=4 | run")),
            },
            Script::new(clock_loop(cli)),
            1,
            o,
            None,
            None,
            Box::new(diag.clone()),
        );
        boot(&mut h);
        h.recv();
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: "c".into(),
            schedule: sched("rb=100000 | run"),
        }))
        .unwrap();
        let r = h.drive(|_, _, _, _| false);
        h.quit();
        assert_eq!(
            r.verdict,
            format!("ERROR workload: exit budget exhausted {words}"),
            "cli={cli}"
        );
        let text = diag.text();
        let s = Summary::find(&text).unwrap_or_else(|| panic!("no data line: {text}"));
        assert_eq!(s.class(), class, "{text}");
        assert_eq!((s.budget, s.exits), (1_000_000, 100_000), "{text}");
        assert_eq!(
            s.kinds.first().map(|k| k.0.as_str()),
            Some("counter"),
            "{text}"
        );
        assert!(
            text.contains("hydo-kvm: exit budget: the workload phase used up its 1,000,000 exits"),
            "{text}"
        );
        if cli {
            assert_eq!(s.timer_taken, 0, "{text}");
        } else {
            assert!(s.timer_taken > 0, "{text}");
        }
    }
    // inside the budget: no line
    let diag = DiagLines::default();
    let (mut h, _) = Host::start_full(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        Script::new(program(3)),
        1,
        KvmOptions::default(),
        None,
        None,
        Box::new(diag.clone()),
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "c".into(),
        schedule: sched("rb=4 | run"),
    }))
    .unwrap();
    let r = to_the_end(&mut h);
    h.quit();
    assert!(r.verdict.starts_with("HYDO-ORACLE: OK"), "{}", r.verdict);
    assert!(!diag.text().contains("exit budget"), "{}", diag.text());
}

/// Milestone 498 (tentative number): a guest thread that loops through system calls while it
/// waits for its timer. Instruction 15 stands for the kernel's system-call entry (`LSTAR`),
/// entered with interrupts off; the loop makes no exit, and the observer proves nothing (it
/// steps no CLI or STI). Only the timer's handler ends the loop, after `ticks` ticks.
fn syscall_program(ticks: u64) -> Program {
    use Op::*;
    let mut p = program(ticks);
    let tail = p.ops.split_off(15);
    let handler = p.ops.len() + 7;
    p.ops.extend([
        Cli, // 15: the system-call entry
        Sti, // the kernel enables interrupts, works, returns
        JmpIfCountBelow(ticks, 15),
        InPair(PORT_CLOCK),
        Print(b"HYDO-ORACLE: OK ticks\n".to_vec()),
        Cli,
        Hlt,
    ]);
    assert_eq!(p.ops.len(), handler);
    p.ops.extend(tail[6..].iter().cloned());
    p.handlers = HashMap::from([(TIMER_VECTOR, handler)]);
    p
}

/// The guest of [`syscall_program`] with its kernel's entry at instruction 15.
fn syscall_script(ticks: u64) -> Script {
    let mut s = Script::new(syscall_program(ticks));
    s.lstar = Some(hydo_kvm::script::ENTRY + 15);
    s
}

/// One run of `rb=4 | run` from S1 with options `o`: its result. A run that the engine ends
/// (a SPIN) is driven with CONT to its end; any other is ended at the guest's exit stop, where
/// its console has the verdict. The image is of the epoch 9, whose defaults leave the clock to
/// the options (from the epoch 10 it is on by default).
fn syscall_run(hv: Script, o: KvmOptions, tag: &str) -> RunResult {
    syscall_run_at(hv, o, Some(9), tag, None)
}

/// [`syscall_run`] of an image built at `epoch` (None: this hydo's); `spin`: whether the engine
/// is expected to end the run (None: when the options leave the clock off).
fn syscall_run_at(
    hv: Script,
    o: KvmOptions,
    epoch: Option<u64>,
    tag: &str,
    spin: Option<bool>,
) -> RunResult {
    let spin = spin.unwrap_or(o.syscall_clock.is_none());
    let (mut h, _) = Host::start_epoch(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        hv,
        1,
        o,
        epoch,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: tag.into(),
        schedule: sched("rb=4 | run"),
    }))
    .unwrap();
    let r = h.drive(|h, _, _, why| {
        if !spin && why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    eprintln!("{tag}: {} fp={}", r.verdict, r.fp);
    h.quit();
    r
}

/// Milestone 517 (tentative number): a guest thread that spins in two loops in turn, each until
/// the timer has ticked a number of times: the first until 2 ticks, the second until 4.
fn two_loops_program() -> Program {
    use Op::*;
    let mut p = program(4);
    let tail = p.ops.split_off(15);
    let handler = p.ops.len() + 10;
    p.ops.extend([
        Sti,                    // 15: the first loop, interrupts on
        Bump,                   // 16
        JmpIfCountBelow(2, 15), // 17
        Bump,                   // 18: the second loop
        Bump,                   // 19
        JmpIfCountBelow(4, 18), // 20
        InPair(PORT_CLOCK),
        Print(b"HYDO-ORACLE: OK ticks\n".to_vec()),
        Cli,
        Hlt,
    ]);
    assert_eq!(p.ops.len(), handler);
    p.ops.extend(tail[6..].iter().cloned());
    p.handlers = HashMap::from([(TIMER_VECTOR, handler)]);
    p
}

/// Milestone 517 (tentative number): with the loop search on, one run names both loops; the run
/// with both in `loop=` passes, twice with one fingerprint; and a worker's next run from S1
/// counts at its own `loop=` only, so it finds both loops again. Milestone 546 (tentative
/// number): only `HYDO_LOOP_CLOCK=search` turns the search on; with `1` (the host's runs again)
/// a run ends at its first loop, and the run again with that loop ends at the second.
#[test]
fn one_run_names_every_loop() {
    let script = || {
        let mut s = Script::new(two_loops_program());
        s.steps = true;
        s
    };
    let search = Some(hydo_engine_proto::loop_clock::SEARCH);
    // without the search the first SPIN ends the run at the first loop
    for (tag, on) in [("one", None), ("one1", Some("1"))] {
        let one = loop_runs(script(), "rb=4 | run", &[tag], true, on).remove(0);
        assert_eq!(
            hydo_engine_proto::spin_loops_at(&one.verdict),
            vec![at_op(15)],
            "{}",
            one.verdict
        );
    }
    // the run again with the first loop ends at the second, a round from the start
    let first = format!("rb=4 loop={:x} | run", at_op(15));
    let two = loop_runs(script(), &first, &["two"], true, Some("1")).remove(0);
    assert_eq!(
        hydo_engine_proto::spin_loops_at(&two.verdict),
        vec![at_op(18)],
        "{}",
        two.verdict
    );
    // with it, one run finds both, and the worker's second run finds both again
    let r = loop_runs(script(), "rb=4 | run", &["s1", "s2"], false, search);
    for x in &r {
        assert_eq!(
            hydo_engine_proto::spin_loops_at(&x.verdict),
            vec![at_op(15), at_op(18)],
            "{}",
            x.verdict
        );
        assert!(
            x.verdict.starts_with("ERROR workload: SPIN"),
            "{}",
            x.verdict
        );
    }
    // the run again with both from the start passes, with one fingerprint, the search on or off
    let boot = format!("rb=4 loop={:x},{:x} | run", at_op(18), at_op(15));
    let a = loop_runs(script(), &boot, &["a"], false, search).remove(0);
    let b = loop_runs(script(), &boot, &["b"], false, None).remove(0);
    assert_eq!(a.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&a.fp, &a.wfp), (&b.fp, &b.wfp));
    // the order of the addresses in loop= changes nothing
    let boot2 = format!("rb=4 loop={:x},{:x} | run", at_op(15), at_op(18));
    let c = loop_run(script(), &boot2, "c", false);
    assert_eq!((&a.fp, &a.wfp), (&c.fp, &c.wfp));
}

#[test]
fn the_system_call_clock_ends_a_loop_through_system_calls() {
    // without the clock the loop gets no tick: the run ends as a SPIN
    let off = KvmOptions {
        spin_secs: Some("0.3".into()),
        ..KvmOptions::default()
    };
    let r = syscall_run(syscall_script(3), off.clone(), "off");
    assert!(
        r.verdict.contains(hydo_engine_proto::SPIN_WORDS),
        "{}",
        r.verdict
    );
    // with it, every 8th call moves the clock by 8 steps: the ticks come, twice the same run
    let on = KvmOptions {
        syscall_clock: Some("8".into()),
        ..off.clone()
    };
    let a = syscall_run(syscall_script(3), on.clone(), "a");
    let b = syscall_run(syscall_script(3), on.clone(), "b");
    assert_eq!(a.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&a.fp, &a.wfp), (&b.fp, &b.wfp));
    // another batch is another run of the guest, as deterministic
    let k3 = KvmOptions {
        syscall_clock: Some("3".into()),
        ..off.clone()
    };
    let c = syscall_run(syscall_script(3), k3.clone(), "c");
    let d = syscall_run(syscall_script(3), k3, "d");
    assert_eq!(c.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&c.fp, &c.wfp), (&d.fp, &d.wfp));
    assert_ne!(a.fp, c.fp);
    // a guest that makes no system call runs as without the clock (`0`: off)
    let mut plain = Script::new(program(3));
    plain.lstar = Some(hydo_kvm::script::ENTRY + 15);
    let zero = KvmOptions {
        syscall_clock: Some("0".into()),
        ..KvmOptions::default()
    };
    let p_off = syscall_run(plain, zero, "p");
    let mut plain = Script::new(program(3));
    plain.lstar = Some(hydo_kvm::script::ENTRY + 15);
    let p_on = syscall_run(plain, on, "q");
    assert_eq!(p_off.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((p_off.fp, p_off.wfp), (p_on.fp, p_on.wfp));
}

/// Milestone 514 (tentative number): a guest thread that loops in user code without a system
/// call and without an exit while it waits for its timer. The loop's state changes in every pass
/// (`Bump`), so the spin observer proves nothing. Only the timer's handler ends the loop, after
/// `ticks` ticks.
fn loop_program(ticks: u64) -> Program {
    use Op::*;
    let mut p = program(ticks);
    let tail = p.ops.split_off(15);
    let handler = p.ops.len() + 7;
    p.ops.extend([
        Sti,                        // 15: the loop, interrupts on
        Bump,                       // 16
        JmpIfCountBelow(ticks, 15), // 17
        InPair(PORT_CLOCK),
        Print(b"HYDO-ORACLE: OK ticks\n".to_vec()),
        Cli,
        Hlt,
    ]);
    assert_eq!(p.ops.len(), handler);
    p.ops.extend(tail[6..].iter().cloned());
    p.handlers = HashMap::from([(TIMER_VECTOR, handler)]);
    p
}

/// The address of instruction `i` of a scripted program.
fn at_op(i: u64) -> u64 {
    hydo_kvm::script::ENTRY + i
}

/// One run of `rb=4 | run` from S1 of a worker booted with `boot`: its result. `spin`: whether
/// the engine is expected to end the run (it is then driven with CONT to its end).
fn loop_run(hv: Script, boot_s: &str, tag: &str, spin: bool) -> RunResult {
    loop_runs(hv, boot_s, &[tag], spin, None).remove(0)
}

/// [`loop_run`] for several runs of one worker, one per tag, with `HYDO_LOOP_CLOCK` at `search`
/// (Milestone 517, tentative number). The image is of the epoch 9, whose defaults leave the loop
/// clock to `search` (from the epoch 10 it is on by default).
fn loop_runs(
    hv: Script,
    boot_s: &str,
    tags: &[&str],
    spin: bool,
    search: Option<&str>,
) -> Vec<RunResult> {
    let o = KvmOptions {
        loop_clock: search.map(String::from),
        ..KvmOptions::default()
    };
    loop_runs_with(hv, boot_s, tags, spin, o)
}

/// [`loop_runs`] with the engine's options `o` (the SPIN after 0.3 s).
fn loop_runs_with(
    hv: Script,
    boot_s: &str,
    tags: &[&str],
    spin: bool,
    o: KvmOptions,
) -> Vec<RunResult> {
    let o = KvmOptions {
        spin_secs: Some("0.3".into()),
        ..o
    };
    let (mut h, _) = Host::start_epoch(
        Mode::Serve {
            boot: Some(sched(boot_s)),
        },
        hv,
        1,
        o,
        Some(9),
    );
    boot(&mut h);
    h.recv();
    let mut out = Vec::new();
    for tag in tags {
        h.tx.send(HostMsg::Request(Request::Ctl {
            tag: tag.to_string(),
            schedule: sched("rb=4 | run"),
        }))
        .unwrap();
        let r = h.drive(|h, _, _, why| {
            if !spin && why == StopWhy::Exit {
                h.cmd(HostCmd::End(None));
                return true;
            }
            false
        });
        eprintln!("{tag}: {} fp={}", r.verdict, r.fp);
        out.push(r);
    }
    h.quit();
    out
}

#[test]
fn the_loop_clock_ends_a_loop_in_user_code() {
    let l = loop_program(3);
    // without it the loop gets no tick: the run ends as a SPIN
    let off = loop_run(Script::new(l.clone()), "rb=4 | run", "off", true);
    assert!(
        off.verdict.contains(hydo_engine_proto::SPIN_WORDS),
        "{}",
        off.verdict
    );
    // with the loop clock at the loop's first instruction the ticks come: twice the same run
    let boot = format!("rb=4 loop={:x} | run", at_op(15));
    let a = loop_run(Script::new(l.clone()), &boot, "a", false);
    let b = loop_run(Script::new(l.clone()), &boot, "b", false);
    assert_eq!(a.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&a.fp, &a.wfp), (&b.fp, &b.wfp));
    // another address of the loop is another run of the guest, as deterministic
    let boot2 = format!("rb=4 loop={:x} | run", at_op(17));
    let c = loop_run(Script::new(l.clone()), &boot2, "c", false);
    let d = loop_run(Script::new(l.clone()), &boot2, "d", false);
    assert_eq!(c.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&c.fp, &c.wfp), (&d.fp, &d.wfp));
    // an address the guest never runs changes nothing
    let p_off = loop_run(Script::new(program(3)), "rb=4 | run", "p", false);
    let never = format!("rb=4 loop={:x} | run", at_op(500));
    let p_on = loop_run(Script::new(program(3)), &never, "q", false);
    assert_eq!(p_off.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((p_off.fp, p_off.wfp), (p_on.fp, p_on.wfp));
}

/// Milestone 557 (tentative number): a process with three addresses in `loop=`. The KVM engine
/// counted at the first two only, so a loop at the third ended the run as a SPIN although
/// `loop=` named it (bug campaign AA's Kestra, a Java virtual machine whose threads spun at three
/// loops on four vCPUs). With the loop clock's room (`HYDO_KVM_LOOP_ROOM`, the default from the
/// epoch 12) all three count: twice the same run. With one or two addresses the room changes
/// nothing.
#[test]
fn a_process_with_three_loops_counts_at_all_three() {
    let l = loop_program(3);
    // two addresses below the loop's, which the scripted guest never runs (without page tables
    // every address counts as mapped code), and the loop's own as the third
    let (a1, a2) = (
        hydo_kvm::script::ENTRY - 0x100,
        hydo_kvm::script::ENTRY - 0x80,
    );
    let three = format!("rb=4 loop={a1:x},{a2:x},{:x} | run", at_op(15));
    let room = |on: bool| KvmOptions {
        loop_room: Some(on),
        ..KvmOptions::default()
    };
    let off = loop_runs_with(Script::new(l.clone()), &three, &["off"], true, room(false)).remove(0);
    assert!(
        off.verdict.contains(hydo_engine_proto::SPIN_WORDS),
        "{}",
        off.verdict
    );
    let a = loop_runs_with(Script::new(l.clone()), &three, &["a"], false, room(true)).remove(0);
    let b = loop_runs_with(Script::new(l.clone()), &three, &["b"], false, room(true)).remove(0);
    assert_eq!(a.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&a.fp, &a.wfp), (&b.fp, &b.wfp));
    // the same three without the room, but the loop's address among the first two: the same run
    let first = format!("rb=4 loop={a1:x},{:x},{:x} | run", at_op(15), at_op(500));
    let c = loop_runs_with(Script::new(l.clone()), &first, &["c"], false, room(false)).remove(0);
    assert_eq!(c.verdict, "HYDO-ORACLE: OK ticks");
    // one address: the room changes nothing
    let one = format!("rb=4 loop={:x} | run", at_op(15));
    let d = loop_runs_with(Script::new(l.clone()), &one, &["d"], false, room(false)).remove(0);
    let e = loop_runs_with(Script::new(l.clone()), &one, &["e"], false, room(true)).remove(0);
    assert_eq!(d.verdict, "HYDO-ORACLE: OK ticks");
    assert_eq!((&d.fp, &d.wfp), (&e.fp, &e.wfp));
}

#[test]
fn a_spin_in_user_code_names_the_loop() {
    // the engine steps the loop and names its smallest address, wherever the kick came
    let mut s = Script::new(loop_program(3));
    s.steps = true;
    let r = loop_run(s, "rb=4 | run", "find", true);
    assert!(
        r.verdict
            .contains(&hydo_engine_proto::spin_loop_words(at_op(15))),
        "{}",
        r.verdict
    );
    assert_eq!(hydo_engine_proto::spin_loop_at(&r.verdict), Some(at_op(15)));
    // the run again with that address ends with the guest's verdict
    let mut s = Script::new(loop_program(3));
    s.steps = true;
    let boot = format!("rb=4 loop={:x} | run", at_op(15));
    let again = loop_run(s, &boot, "again", false);
    assert_eq!(again.verdict, "HYDO-ORACLE: OK ticks");
}

#[test]
fn the_system_call_clock_is_the_default_from_the_epoch_10() {
    let o = KvmOptions {
        spin_secs: Some("0.3".into()),
        ..KvmOptions::default()
    };
    // an image of the epoch 9 runs as before: the loop ends as a SPIN
    let nine = syscall_run_at(syscall_script(3), o.clone(), Some(9), "nine", Some(true));
    assert!(
        nine.verdict.contains(hydo_engine_proto::SPIN_WORDS),
        "{}",
        nine.verdict
    );
    // an image of the epoch 10 has the clock, with its default batch
    let ten = syscall_run_at(syscall_script(3), o.clone(), Some(10), "ten", Some(false));
    assert_eq!(ten.verdict, "HYDO-ORACLE: OK ticks");
    // the epoch 10's kernel command line has `norandmaps` too (Milestone 517, tentative number)
    let k = KvmOptions {
        syscall_clock: Some(format!(
            "{}:{}",
            hydo_kvm::syscalls::DEFAULT_K,
            hydo_kvm::syscalls::DEFAULT_STEPS
        )),
        cmdline_extra: Some("norandmaps".into()),
        ..o
    };
    let same = syscall_run_at(syscall_script(3), k, Some(9), "same", Some(false));
    assert_eq!(same.verdict, "HYDO-ORACLE: OK ticks");
    // the image's epoch is in no fingerprint of the scripted guest: the same run
    assert_eq!((&ten.fp, &ten.wfp), (&same.fp, &same.wfp));
}

/// [`s1_and_fresh_at`] for the guest of [`syscall_script`] with the system-call clock on.
fn syscall_s1_and_fresh_at(k: u64, s: &str) -> (RunResult, RunResult, String) {
    let o = || KvmOptions {
        syscall_clock: Some("8".into()),
        ..KvmOptions::default()
    };
    let (mut h, _) = Host::start_machine(
        Mode::Serve {
            boot: Some(sched(s)),
        },
        syscall_script(3),
        1,
        o(),
    );
    h.drive(|h, n, _, _| {
        if n == 1 {
            h.snap("S0");
        }
        if n == k {
            h.snap("S1");
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    h.recv(); // READY
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "w".into(),
        schedule: sched(s),
    }))
    .unwrap();
    let w = to_the_end(&mut h);
    let wlog = h.log.join("\n");
    h.quit();
    let (mut f, _) = Host::start_machine(Mode::One(sched(s)), syscall_script(3), 1, o());
    let r = f.drive(|h, n, phase, why| {
        if phase == Phase::Boot && n == 1 {
            h.snap("S0");
        }
        if phase == Phase::Boot && n == k {
            h.snap("S1");
        }
        if why == StopWhy::Exit {
            h.cmd(HostCmd::End(None));
            return true;
        }
        false
    });
    f.join.take().unwrap().join().unwrap();
    let logs = format!("from S1:\n{wlog}\nfresh boot:\n{}", f.log.join("\n"));
    (w, r, logs)
}

#[test]
fn the_system_call_clock_a_run_from_s1_equals_a_fresh_boot() {
    // with a stop at every exit, S1 lands on the clock's events too (the loop starts at the
    // boot's 14th exit), where the vCPU stands at the system-call entry and the count starts
    // again
    for k in [2, 14, 15, 16, 17, 18, 19, 20, 30, 40] {
        let (w, f, logs) = syscall_s1_and_fresh_at(k, "rb=1 | run");
        assert_eq!(f.verdict, "HYDO-ORACLE: OK ticks", "{logs}");
        assert_eq!(
            (w.fp, w.wfp, w.extras),
            (f.fp, f.wfp, f.extras),
            "S1 at boot stop {k}: the run from S1 differs from the fresh boot\n{logs}"
        );
    }
}

/// Milestone 564 (tentative number): a guest that reads the clock from the clock page sees the
/// values it sees when every read is an exit, and its timer interrupts come at the same reads.
/// The program reads the clock in a loop while the timer ticks every 40 steps, prints the clock
/// in each tick's handler and at the end; with the page off (`HYDO_KVM_CLOCK_PAGE=0`) every read
/// is an exit. Its system calls in the page make the system-call clock's events.
fn clock_page_program(reads: u64, syscalls: u64) -> Program {
    use Op::*;
    const PV_AT: u64 = 0x80_0000;
    let mut ops = vec![
        Out(0x21, 1, 0xff),
        Out(0xa1, 1, 0xff),
        Out(0x20, 1, 0x11),
        Out(0x21, 1, 0x30),
        Out(0x21, 1, 0x04),
        Out(0x21, 1, 0x01),
        Out(0xa0, 1, 0x11),
        Out(0xa1, 1, 0x38),
        Out(0xa1, 1, 0x02),
        Out(0xa1, 1, 0x01),
        Out(0x21, 1, 0xfe), // IRQ 0 only
        Print(b"boot\n".to_vec()),
        // the registration: two exits whether the engine offers the page or not
        In(PORT_CTL, 4), // 12
        JmpIfBelow(2, 16),
        Out(PORT_PV, 4, PV_AT as u32),
        Jmp(17),
        Out(0x80, 1, 0),             // 16
        Out(PORT_TIMER, 4, 100_000), // 17
        Sti,
        PvClock(PV_AT), // 19
        Inc,
        JmpIfCountBelow(reads, 19),
        Cli,
        PvClock(PV_AT),
        PrintAcc,
    ];
    // the system calls with interrupts off, as at the kernel's entry
    let sys = ops.len();
    ops.extend([
        PvSyscall(PV_AT),
        Bump,
        Inc,
        JmpIfCountBelow(reads + syscalls, sys),
    ]);
    ops.extend([
        Cli,
        PvClock(PV_AT),
        PrintAcc,
        Print(b"HYDO-ORACLE: OK clock page\n".to_vec()),
        Hlt,
    ]);
    let handler = ops.len();
    ops.extend([
        PvClock(PV_AT),
        PrintAcc,
        Out(0x20, 1, 0x60), // specific EOI, line 0
        Out(PORT_TIMER, 4, 100_000),
        Iret,
    ]);
    Program {
        ops,
        handlers: HashMap::from([(TIMER_VECTOR, handler)]),
    }
}

/// One run of `prog` from S1 with the clock page on or off: the console's lines and the result.
fn clock_page_run(prog: Program, on: bool) -> (Vec<String>, RunResult) {
    clock_page_run_at(prog, on, None)
}

/// [`clock_page_run`] with the kernel's system-call entry (`LSTAR`) at `lstar`, where the
/// system-call clock's breakpoint goes until the guest registers the page.
fn clock_page_run_at(prog: Program, on: bool, lstar: Option<u64>) -> (Vec<String>, RunResult) {
    let o = KvmOptions {
        clock_page: Some(on),
        ..KvmOptions::default()
    };
    let mut hv = Script::new(prog);
    hv.lstar = lstar;
    let (mut h, _out) = Host::start_machine(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        hv,
        1,
        o,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "t".into(),
        schedule: sched("rb=1000 | run"),
    }))
    .unwrap();
    let mut lines = Vec::new();
    let r = loop {
        match h.recv() {
            EngineMsg::Event { event, .. } => lines.push(String::from_utf8(event.text).unwrap()),
            EngineMsg::Stop { stop, .. } => {
                if stop.why == StopWhy::Exit {
                    h.cmd(HostCmd::End(None));
                } else {
                    h.cmd(HostCmd::Cont);
                }
            }
            EngineMsg::Result(r) => break *r,
            _ => {}
        }
    };
    h.quit();
    (lines, r)
}

#[test]
fn the_clock_page_gives_the_clock_and_ticks_of_reads_that_exit() {
    let (off, r_off) = clock_page_run(clock_page_program(500, 0), false);
    let (on, r_on) = clock_page_run(clock_page_program(500, 0), true);
    // 500 reads, a tick every 40 steps: about a dozen ticks, each with the clock it read
    let ticks = off.iter().filter(|l| l.len() == 16).count();
    assert!(ticks >= 10, "{off:?}");
    assert_eq!(on, off);
    assert!(r_on.verdict.contains("OK clock page"), "{}", r_on.line);
    assert!(r_off.verdict.contains("OK clock page"), "{}", r_off.line);
    // the page is in RAM and its address in the machine's state: another fingerprint
    assert_ne!(r_on.fp, r_off.fp);
    // and each run of the same schedule gives the same values
    let (on2, r_on2) = clock_page_run(clock_page_program(500, 0), true);
    assert_eq!((on2, r_on2.fp), (on, r_on.fp));
}

#[test]
fn system_calls_counted_in_the_clock_page_make_the_clock_events() {
    // 130 system calls without an exit between them: two events of the system-call clock (every
    // 64th, 8 steps each), so the clock read after them is 2 x 8 + 1 steps after the one before.
    // The kernel's system-call entry is at the loop's second operation: the breakpoint there
    // goes out at the page's registration (a breakpoint left in would stop the loop for good).
    let prog = clock_page_program(10, 130);
    let at = prog.ops.iter().position(|o| matches!(o, Op::Bump)).unwrap();
    let (lines, r) = clock_page_run_at(prog, true, Some(ENTRY + at as u64));
    let clocks: Vec<u64> = lines
        .iter()
        .filter(|l| l.len() == 16)
        .map(|l| u64::from_str_radix(l, 16).unwrap())
        .collect();
    assert!(r.verdict.contains("OK clock page"), "{}", r.line);
    let n = clocks.len();
    assert!(n >= 2, "{lines:?}");
    // the last two reads, before and after the system calls: the 17 bytes of the first print
    // (17 exits), the two events (8 steps each) and the read itself
    let d = clocks[n - 1] - clocks[n - 2];
    assert_eq!(d, (17 + 2 * 8 + 1) * STEP_DEFAULT, "{clocks:?}");
    // without the page the same program's system calls make no event
    let (lines_off, _) = clock_page_run(clock_page_program(10, 130), false);
    let off: Vec<u64> = lines_off
        .iter()
        .filter(|l| l.len() == 16)
        .map(|l| u64::from_str_radix(l, 16).unwrap())
        .collect();
    let m = off.len();
    assert_eq!(off[m - 1] - off[m - 2], (17 + 1) * STEP_DEFAULT, "{off:?}");
}

/// Milestone 569 (tentative number): a program that writes its lines to the console with the
/// console's strings when the engine offers them (the interface version 3), and one byte at a
/// time to the 16550 when it does not. Then it reads the clock and prints it.
fn console_strings_program(lines: u64) -> Program {
    use Op::*;
    const PV_AT: u64 = 0x80_0000;
    let line = b"a line of the guest's console\n".to_vec();
    let ops = vec![
        // S1 (the boot's 4th exit) comes inside this line, before any string
        Print(b"the program starts\n".to_vec()),
        In(PORT_CTL, 4),
        JmpIfBelow(2, 9),
        Out(PORT_PV, 4, PV_AT as u32),
        JmpIfBelow(3, 9),
        PvPrint(PV_AT, line.clone()), // 5
        Inc,
        JmpIfCountBelow(lines, 5),
        Jmp(12),
        Print(line), // 9
        Inc,
        JmpIfCountBelow(lines, 9),
        Cli, // 12
        PvClock(PV_AT),
        PrintAcc,
        Print(b"HYDO-ORACLE: OK console strings\n".to_vec()),
        Hlt,
    ];
    Program {
        ops,
        handlers: HashMap::new(),
    }
}

/// One run of `prog` from S1 with the clock page and the console's strings on or off.
fn console_strings_run(prog: Program, page: bool, strings: bool) -> (Vec<String>, RunResult) {
    let o = KvmOptions {
        clock_page: Some(page),
        console_strings: Some(strings),
        ..KvmOptions::default()
    };
    let (mut h, _out) = Host::start_machine(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        Script::new(prog),
        1,
        o,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "t".into(),
        schedule: sched("rb=1000 | run"),
    }))
    .unwrap();
    let mut lines = Vec::new();
    let r = loop {
        match h.recv() {
            EngineMsg::Event { event, .. } => lines.push(String::from_utf8(event.text).unwrap()),
            EngineMsg::Stop { stop, .. } => {
                if stop.why == StopWhy::Exit {
                    h.cmd(HostCmd::End(None));
                } else {
                    h.cmd(HostCmd::Cont);
                }
            }
            EngineMsg::Result(r) => break *r,
            _ => {}
        }
    };
    h.quit();
    (lines, r)
}

#[test]
fn the_console_strings_give_the_same_bytes_in_one_exit_each() {
    let n = 20;
    let (strings, r_s) = console_strings_run(console_strings_program(n), true, true);
    let (page, r_p) = console_strings_run(console_strings_program(n), true, false);
    let (none, r_n) = console_strings_run(console_strings_program(n), false, true);
    for r in [&r_s, &r_p, &r_n] {
        assert!(r.verdict.contains("OK console strings"), "{}", r.line);
    }
    // the same lines in the same order; only the clock read at the end differs
    let text =
        |v: &[String]| -> Vec<String> { v.iter().filter(|l| l.len() != 16).cloned().collect() };
    assert_eq!(text(&strings), text(&page), "{strings:?}\n{page:?}");
    assert_eq!(text(&page), text(&none));
    assert_eq!(
        text(&strings)
            .iter()
            .filter(|l| l.as_str() == "a line of the guest's console")
            .count(),
        n as usize,
        "{strings:?}"
    );
    // one exit for each line instead of one for each of its 30 bytes
    let clock = |v: &[String]| {
        let c: Vec<u64> = v
            .iter()
            .filter(|l| l.len() == 16)
            .map(|l| u64::from_str_radix(l, 16).unwrap())
            .collect();
        assert_eq!(c.len(), 1, "{v:?}");
        c[0]
    };
    assert_eq!(
        clock(&page) - clock(&strings),
        n * 29 * STEP_DEFAULT,
        "{strings:?}\n{page:?}"
    );
    // without the strings, the page's run is the one of before (the interface version 2)
    assert_ne!(r_s.fp, r_p.fp);
    // and each run of the same schedule gives the same values
    let (again, r_again) = console_strings_run(console_strings_program(n), true, true);
    assert_eq!((again, r_again.fp, r_again.wfp), (strings, r_s.fp, r_s.wfp));
}

#[test]
fn typed_input_comes_through_the_clock_page_in_one_exit() {
    // Milestone 569 (tentative number): a guest of the version 3 takes the host's typed input
    // with one IN of the console port and writes it back as one string
    use Op::*;
    const PV_AT: u64 = 0x80_0000;
    let prog = Program {
        ops: vec![
            Print(b"the program starts\n".to_vec()),
            In(PORT_CTL, 4),
            JmpIfBelow(3, 9),
            Out(PORT_PV, 4, PV_AT as u32),
            In(PORT_CONS, 4), // 4
            PvEchoRx(PV_AT),
            Inc,
            JmpIfCountBelow(300, 4),
            Jmp(10),
            Print(b"no console strings\n".to_vec()),    // 9
            Print(b"HYDO-ORACLE: OK typed\n".to_vec()), // 10
            Cli,
            Hlt,
        ],
        handlers: HashMap::new(),
    };
    let o = KvmOptions {
        clock_page: Some(true),
        console_strings: Some(true),
        ..KvmOptions::default()
    };
    let (mut h, _out) = Host::start_machine(
        Mode::Serve {
            boot: Some(sched("rb=4 | run")),
        },
        Script::new(prog),
        1,
        o,
    );
    boot(&mut h);
    h.recv();
    h.tx.send(HostMsg::Request(Request::Ctl {
        tag: "t".into(),
        schedule: sched("rb=1000 | run"),
    }))
    .unwrap();
    let mut lines = Vec::new();
    let mut sent = false;
    let r = loop {
        match h.recv() {
            EngineMsg::Event { event, .. } => lines.push(String::from_utf8(event.text).unwrap()),
            EngineMsg::Stop { stop, .. } => {
                if !sent {
                    sent = true;
                    h.cmd(HostCmd::Send {
                        at: 0,
                        bytes: b"hello, typed input\n".to_vec(),
                    });
                    match h.answer() {
                        Answer::Send(_) => {}
                        a => panic!("{a:?}"),
                    }
                }
                if stop.why == StopWhy::Exit {
                    h.cmd(HostCmd::End(None));
                } else {
                    h.cmd(HostCmd::Cont);
                }
            }
            EngineMsg::Result(r) => break *r,
            _ => {}
        }
    };
    h.quit();
    assert!(r.verdict.contains("OK typed"), "{}", r.line);
    assert!(lines.iter().any(|l| l == "hello, typed input"), "{lines:?}");
    assert!(
        !lines.iter().any(|l| l == "no console strings"),
        "{lines:?}"
    );
}
