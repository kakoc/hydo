//! Drives one conversation: reads the engine's stops, turns the console lines into what the
//! controller sees (through the agent session of `hydo-agent-proto`, with its version rule and
//! line numbering), acknowledges every command the agent answered, asks the controller what to
//! do, carries it out on the engine, and writes the control transcript.
//!
//! The engine is behind [`Link`] (the lock-step protocol of M118/M119; `crate::lockstep_link`
//! adapts `hydo_engine::lockstep::Lockstep`, and the tests use a scripted engine and agent). The
//! runner decides nothing about the run: after a restore it sends the protocol's
//! resynchronisation (a CAN byte and a `sync`) before the controller's first command, and it
//! acknowledges a send to the engine at the stop where the agent's answer to it is seen (the
//! proof that its bytes left the serial queue, M118's snapshot rule).

use crate::control::{Action, Controller, Ending, EngineAction, Out, Seen, StopInfo, VTime, When};
use crate::transcript::{Header, Record, Transcript};
use hydo_agent_proto::frame::{deframe_line, Deframed};
use hydo_agent_proto::line::{AgentLine, HostLine};
use hydo_agent_proto::msg::{Command, Event};
use hydo_agent_proto::{Incoming, Session};
use std::collections::BTreeMap;
use std::fmt;

/// An engine error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError(pub String);

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LinkError {}

/// What the engine reported next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkNext {
    /// A stop, with the complete console lines written since the previous one.
    Stop { stop: StopInfo, lines: Vec<Vec<u8>> },
    /// The run ended without the host ending it (the engine's RESULT line, or why).
    Done(String),
}

/// One controlled run on an engine, in lock step.
pub trait Link {
    fn next_stop(&mut self) -> Result<LinkNext, LinkError>;
    /// Type `bytes` at the first stop at or after `at`; the engine's number of the send.
    fn send(&mut self, at: VTime, bytes: &[u8]) -> Result<u64, LinkError>;
    /// The guest has read send `send`.
    fn ack(&mut self, send: u64) -> Result<(), LinkError>;
    fn snap(&mut self, name: &str) -> Result<(), LinkError>;
    fn engine(&mut self, a: &EngineAction) -> Result<(), LinkError>;
    /// Run on to the next stop.
    fn cont(&mut self) -> Result<(), LinkError>;
    /// Milestone 467: run on to the next stop, where the controller would only go on at the
    /// stops before it that bring nothing (no line, no send typed, no change of the disk's
    /// power). A link whose engine can skip such stops says so to the engine (`QUIET`) before `CONT`;
    /// the default goes on as [`Link::cont`], which every link that wraps another and looks at
    /// every stop keeps.
    fn cont_quiet(&mut self) -> Result<(), LinkError> {
        self.cont()
    }
    /// End the run here; the engine's RESULT line.
    fn end(&mut self, e: &Ending) -> Result<String, LinkError>;
    /// A power cut at this stop ([`Ending::PowerCut`]): the stop is over, and the engine's next
    /// stop is the recovery VM's first (restored from S0 with the flushed data disk), where the
    /// recovery conversation starts. What the link says about it (M126; the default ends the
    /// run, as a link without a recovery VM does).
    fn cut(&mut self, e: &Ending) -> Result<String, LinkError> {
        self.end(e)
    }
    /// A reboot at this stop ([`Ending::Reboot`], Milestone 263): the stop is over, and the
    /// engine's next stop is the new boot's first (restored from S0 with the disks' flushed
    /// bytes, in the workload phase). The default refuses: a link without a new boot.
    fn reboot(&mut self, _e: &Ending) -> Result<String, LinkError> {
        Err(LinkError("this engine link cannot reboot the guest".into()))
    }
    /// Whether the last [`Link::engine`] action became a power cut on the engine's side: a
    /// `cf=` schedule's disk lost power at its k-th flush, so the workload's end
    /// ([`EngineAction::DiskFaultsOff`]) carries the run into the recovery VM at the next CONT,
    /// as a shell image's run does at the workload marker (M126).
    fn engine_cut(&self) -> bool {
        false
    }
    /// Milestone 261: whether the engine said at the last stop that a `cf=` schedule's disk has
    /// lost power (its k-th flush came). The runner tells the controller once
    /// ([`Seen::DiskDark`]); a link without `cf=` never says so.
    fn disk_dark(&self) -> bool {
        false
    }
    /// Called at every stop after the runner acknowledged the agent's replies (and typed the
    /// resynchronisation after a restore), before the controller decides: where the state search
    /// takes its snapshots and where a branch goes live (docs/design/state-search.md). A link
    /// that wraps another calls the inner one first.
    fn before_step(&mut self, _stop: &StopInfo, _seen: &[Seen]) -> Result<(), LinkError> {
        Ok(())
    }
    /// Milestone 449: at a stop where the engine ended the run (`why=exit`: its exit budget
    /// spent, a SPIN, a halted guest), the end of each file of `paths` that the stop's state
    /// holds: (the path, the file's size, its last bytes). The guest never runs again, so its
    /// agent cannot read them; a link that can read the stop's memory does. Nothing reaches the
    /// guest and the transcript does not change.
    fn engine_ended(&mut self, _stop: &StopInfo, _paths: &[String]) -> Vec<(String, u64, Vec<u8>)> {
        Vec::new()
    }
    /// Whether the link wants [`Link::at_range_start`] (Milestone 340): the runner then asks
    /// the controller at every stop whether its step starts a workload step range.
    fn wants_range_starts(&self) -> bool {
        false
    }
    /// Called at a stop where the controller's step started a workload step range, after the
    /// step and before any of its commands goes to the link, so that nothing reached the guest
    /// since [`Link::before_step`] (Milestone 340: where a shrink's run takes its snapshots,
    /// docs/design/shrink-snapshots.md). A link that wraps another and does not take them itself
    /// passes both calls on.
    fn at_range_start(&mut self, _stop: &StopInfo) -> Result<(), LinkError> {
        Ok(())
    }
    /// Milestone 563 (tentative number): what the run's resource account read so far, for a
    /// snapshot taken now (None: the link takes no account). A link that wraps another passes
    /// the call on.
    fn account_progress(&self) -> Option<crate::resources::Progress> {
        None
    }
    /// Milestone 568 (tentative number): the controller's step at this stop saw the workload's
    /// `ops`-th command end ([`crate::Controller::ops_ended`]), before any of the step's commands
    /// went to the link. Where the leak finder reads the services' counts. A link that wraps
    /// another passes the call on.
    fn at_ops(&mut self, _stop: &StopInfo, _ops: u64) -> Result<(), LinkError> {
        Ok(())
    }
    /// Milestone 568 (tentative number): the verdict to give in place of the controller's `v`
    /// (the leak finder's, when `v` is OK and a count grew with the commands); None: `v`. A link
    /// that wraps another passes the call on.
    fn amend_verdict(&mut self, _v: &str) -> Option<String> {
        None
    }
    /// The run's timing from this stop on (the engine's `TIME`; a schedule's `br=` point).
    fn timing(&mut self, _tokens: &str) -> Result<(), LinkError> {
        Err(LinkError(
            "this engine link cannot change the timing at a stop (br=)".into(),
        ))
    }
}

/// How a conversation ends at the engine (M126).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunOpts {
    /// [`Ending::AtSnapshot`] ends the engine's run (END). Off for a fresh boot whose run goes on
    /// at the same stop (`one`): the next conversation then starts with [`Start::Here`].
    pub end_at_snapshot: bool,
}

impl Default for RunOpts {
    fn default() -> RunOpts {
        RunOpts {
            end_at_snapshot: true,
        }
    }
}

/// The report lines the shell init prints at the end of the workload, which the engine reads for
/// the recovery boot (hvx_explore's `oracle_cmd`): the acknowledged and the failed ids.
pub const ACKED_PREFIX: &str = "hydo-explore-acked:";
pub const FAILED_PREFIX: &str = "hydo-explore-failed:";

/// Milestone 521: the acknowledged ids of the last acked report of `t`: the lines of its
/// `hydo-explore-acked-lines:` line when the controller wrote one (a line of the acked file with
/// several words), else the words of its `hydo-explore-acked:` line, as before.
fn acked_ids(t: &Transcript) -> Vec<String> {
    let lines_prefix = crate::schedule::ACKED_LINES_PREFIX;
    for l in t.report_lines().into_iter().rev() {
        if let Some(r) = l.strip_prefix(lines_prefix) {
            if let Ok(v) = serde_json::from_str::<Vec<String>>(r.trim()) {
                return v;
            }
        }
        if l.starts_with(ACKED_PREFIX) {
            break;
        }
    }
    report_ids(t, ACKED_PREFIX)
}

/// The ids of the last `prefix` report line of `t` (what the engine reads from the console).
fn report_ids(t: &Transcript, prefix: &str) -> Vec<String> {
    t.report_lines()
        .into_iter()
        .rev()
        .find_map(|l| l.strip_prefix(prefix))
        .map(|r| r.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Where the agent conversation stands at a snapshot: what a conversation that resumes from it
/// needs (the hello fixes the protocol version and the ops; the numbers continue).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPoint {
    pub snapshot: String,
    /// The hello as the agent sent it (its JSON text).
    pub hello: String,
    pub next_id: u64,
    pub next_seq: u64,
}

/// How the conversation starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// A fresh boot: the agent's hello comes first.
    Boot,
    /// From a snapshot: the runner resynchronises first.
    Resume(AgentPoint),
    /// At the stop where the previous conversation of the same engine run ended without ending
    /// the run (a fresh boot's S1, [`RunOpts::end_at_snapshot`] off): as [`Start::Resume`] from
    /// that point, at that same stop. Its record says `why=resume`, as the stop a worker's CTL
    /// run starts with does, so the two runs write the same transcript.
    Here { point: AgentPoint, stop: StopInfo },
}

/// What a conversation gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub ending: Option<Ending>,
    pub transcript: Transcript,
    /// The engine's RESULT line (or why the run ended).
    pub result: String,
    /// The agent's position at each snapshot taken.
    pub snapshots: Vec<AgentPoint>,
    /// The stop the conversation ended at (None when the engine ended it).
    pub last_stop: Option<StopInfo>,
    /// The guest's own console lines (not the agent's framed lines), each with the number of the
    /// stop that reported it: what the guest's programs print on /dev/console, such as the
    /// `HYDO-HIST` records of a history recorder and the SDKs' `HYDO-ASSERT` records (M128).
    /// They are not part of the transcript; [`crate::agent::console_text`] puts them between
    /// the report lines, where the shell init's console has them.
    pub console: Vec<(u64, String)>,
    /// Milestone 328: when the engine ended the run by itself (its exit budget), the verdict
    /// the controller gives in place of the engine's ([`Controller::engine_ended`]): the engine's
    /// with what was running, or the violation of an `eventually` check that kept failing. None:
    /// the engine's verdict stands. The fingerprint and the transcript are the engine's.
    pub engine_verdict: Option<String>,
    /// Milestone 420: every composed command's output as the host read it (not part of the
    /// transcript; [`crate::outputs`]).
    pub outputs: Vec<crate::outputs::CmdOutput>,
    /// Milestone 463 (tentative number): the agent's events the runner saw (exits, ends of
    /// commands and probes, refusals), each with its stop, as the agent's JSON line without its
    /// sequence number ([`crate::outputs::agent_event_json`]). Not part of the transcript: on hvx
    /// the agent's lines go over the host-call port, so the run's console has none of them, and
    /// a failed run keeps them ([`crate::outputs::write_agent_events`]).
    pub events: Vec<(StopInfo, serde_json::Value)>,
}

/// Why a conversation could not be carried out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    Link(LinkError),
    /// The controller asked for something the protocol does not allow (an op the agent does not
    /// offer, a command before the hello, a command id out of order).
    Protocol(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Link(e) => write!(f, "engine: {e}"),
            RunError::Protocol(e) => write!(f, "control: {e}"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<LinkError> for RunError {
    fn from(e: LinkError) -> RunError {
        RunError::Link(e)
    }
}

/// The cadence as the transcript names it: the schedule's `rb=` host token, or `default`.
pub fn cadence_of(schedule: Option<&hydo_schedule::Schedule>) -> String {
    schedule
        .and_then(|s| s.host_token("rb"))
        .map(|t| t.to_string())
        .unwrap_or_else(|| "default".into())
}

fn hello_text(s: &Session) -> String {
    AgentLine::Event {
        v: s.proto(),
        seq: 0,
        ev: Event::Hello(s.hello().clone()),
    }
    .encode()
}

struct Writer {
    t: Transcript,
    pending_stop: Option<Record>,
}

impl Writer {
    fn push(&mut self, r: Record) {
        if let Some(s) = self.pending_stop.take() {
            self.t.records.push(s);
        }
        self.t.records.push(r);
    }
}

/// Carry out one conversation. The header's `controller` is the controller's name.
pub fn run(
    link: &mut dyn Link,
    ctl: &mut dyn Controller,
    start: Start,
    header: Header,
) -> Result<Finished, RunError> {
    run_with(link, ctl, start, header, RunOpts::default())
}

/// [`run`] with [`RunOpts`].
pub fn run_with(
    link: &mut dyn Link,
    ctl: &mut dyn Controller,
    start: Start,
    mut header: Header,
    opts: RunOpts,
) -> Result<Finished, RunError> {
    header.controller = ctl.name().to_string();
    let mut session: Option<Session> = None;
    let mut need_sync = false;
    let mut here = None;
    if let Start::Resume(p) | Start::Here { point: p, .. } = &start {
        let mut s = Session::from_hello(&p.hello)
            .map_err(|e| RunError::Protocol(format!("the snapshot's hello: {e}")))?;
        s.resume_at(p.next_id, p.next_seq);
        session = Some(s);
        need_sync = true;
    }
    if let Start::Here { stop, .. } = &start {
        here = Some(StopInfo {
            why: crate::control::Why::Resume,
            ..*stop
        });
    }
    let mut w = Writer {
        t: Transcript::new(header),
        pending_stop: None,
    };
    let mut send_of: BTreeMap<u64, u64> = BTreeMap::new();
    let mut snapshots = Vec::new();
    let mut console: Vec<(u64, String)> = Vec::new();
    let mut dark = false;
    // Milestone 568: the workload's commands ended so far ([`Controller::ops_ended`])
    let mut ops_seen = 0u64;
    let mut outs = crate::outputs::Collector::default();
    outs.services(ctl.service_logs());
    let mut events: Vec<(StopInfo, serde_json::Value)> = Vec::new();
    loop {
        let next = match here.take() {
            Some(stop) => LinkNext::Stop {
                stop,
                lines: Vec::new(),
            },
            None => link.next_stop()?,
        };
        let (stop, lines) = match next {
            LinkNext::Done(r) => {
                let engine_verdict = r
                    .split_once(" verdict=")
                    .and_then(|(_, v)| ctl.engine_ended(v.trim()));
                return Ok(Finished {
                    ending: None,
                    transcript: w.t,
                    result: r,
                    snapshots,
                    last_stop: None,
                    console,
                    engine_verdict,
                    outputs: outs.finish(),
                    events: std::mem::take(&mut events),
                });
            }
            LinkNext::Stop { stop, lines } => (stop, lines),
        };
        let mut seen = Vec::new();
        let mut acks = Vec::new();
        let mut stop_events = Vec::new();
        for l in &lines {
            let item = match &mut session {
                None => match deframe_line(l) {
                    Deframed::Other(t) => Seen::Console(t),
                    Deframed::Corrupt { line, why } => Seen::Broken(format!("{why}: {line}")),
                    Deframed::Agent(json) => match Session::from_hello(&json) {
                        Ok(s) => {
                            let h = s.hello().clone();
                            session = Some(s);
                            Seen::Hello(h)
                        }
                        Err(e) => Seen::Broken(e.to_string()),
                    },
                },
                Some(s) => match s.console_line(l) {
                    None => Seen::Console(String::from_utf8_lossy(l).into_owned()),
                    Some(Err(e)) => Seen::Broken(e.to_string()),
                    Some(Ok(Incoming::Reply { id, body })) => {
                        acks.push(id);
                        Seen::Reply { id, body }
                    }
                    Some(Ok(Incoming::Refused {
                        id: Some(id),
                        error,
                    })) => {
                        acks.push(id);
                        Seen::Refused { id, error }
                    }
                    Some(Ok(Incoming::Refused { id: None, error })) => Seen::Broken(format!(
                        "the agent refused a line it could not read: {} {}",
                        error.err, error.msg
                    )),
                    Some(Ok(Incoming::Event(ev))) => Seen::Event(ev),
                    Some(Ok(Incoming::UnknownEvent { ev })) => Seen::UnknownEvent(ev),
                },
            };
            if let Seen::Reply { id, body } = &item {
                outs.replied(*id, body);
            }
            if let Seen::Event(ev) = &item {
                outs.event(ev);
            }
            if let Seen::Console(t) = &item {
                console.push((stop.n, t.trim_end_matches(['\r', '\n']).to_string()));
            }
            if let Some(v) = crate::outputs::agent_event_json(&item) {
                stop_events.push(v);
            }
            seen.push(item);
        }
        // Milestone 261: the disk lost power at a cf= schedule's k-th flush, after the lines
        // the guest wrote before this stop
        if !dark && link.disk_dark() {
            dark = true;
            seen.push(Seen::DiskDark);
        }
        let seen_n = session.as_ref().map(|s| s.position().1).unwrap_or(0);
        let stop = StopInfo {
            seen: seen_n,
            ..stop
        };
        events.extend(stop_events.into_iter().map(|v| (stop, v)));
        w.pending_stop = Some(Record::Stop {
            n: stop.n,
            at: stop.at,
            why: stop.why,
            seen: seen_n,
        });
        for id in acks {
            if let Some(eid) = send_of.remove(&id) {
                link.ack(eid)?;
                w.push(Record::Ack {
                    n: stop.n,
                    id,
                    send: eid,
                });
            }
        }
        if need_sync {
            need_sync = false;
            let s = session.as_mut().expect("a resumed session");
            let o = s
                .sync(stop.at)
                .map_err(|e| RunError::Protocol(e.to_string()))?;
            let eid = link.send(stop.at, &o.bytes)?;
            send_of.insert(o.id, eid);
            w.push(Record::Send {
                n: stop.n,
                id: o.id,
                at: stop.at,
                bytes: String::from_utf8_lossy(&o.bytes).into_owned(),
                by: "runner".into(),
            });
        }
        link.before_step(&stop, &seen)?;
        // Milestone 449: the services' logs of a run that the engine ended, from the stop's state
        if stop.why == crate::control::Why::Exit {
            let got = link.engine_ended(&stop, &outs.log_paths());
            outs.engine_logs(got);
        }
        let next_id = session.as_ref().map(|s| s.position().0).unwrap_or(1);
        let ranges = link.wants_range_starts().then(|| ctl.ranges_started());
        let mut out = Out::new(next_id);
        ctl.step(&stop, &seen, &mut out);
        // Milestone 568 (tentative number): the step saw more of the workload's commands end;
        // its commands are not sent yet
        let ops = ctl.ops_ended();
        if ops > ops_seen {
            ops_seen = ops;
            link.at_ops(&stop, ops)?;
        }
        // Milestone 340: the step started a step range. Its commands are not sent yet, so a
        // snapshot here holds the guest as it was before the controller decided at this stop.
        if ranges.is_some_and(|r| ctl.ranges_started() > r) {
            link.at_range_start(&stop)?;
        }
        let mut ended = None;
        for a in out.into_actions() {
            match a {
                Action::Send { id, at, cmd, by } => {
                    let s = session.as_mut().ok_or_else(|| {
                        RunError::Protocol(format!(
                            "{by} sent {} before the agent's hello",
                            cmd.name()
                        ))
                    })?;
                    check_offered(s, &cmd)?;
                    if id != s.position().0 {
                        return Err(RunError::Protocol(format!(
                            "command id {id} where {} is next",
                            s.position().0
                        )));
                    }
                    s.note_sent(id, cmd.name());
                    outs.sent(id, &cmd);
                    let mut text = HostLine::new(id, cmd).encode();
                    text.push('\n');
                    let at = match at {
                        When::Now => stop.at,
                        When::At(t) => t,
                    };
                    let eid = link.send(at, text.as_bytes())?;
                    send_of.insert(id, eid);
                    w.push(Record::Send {
                        n: stop.n,
                        id,
                        at,
                        bytes: text,
                        by,
                    });
                }
                Action::Report { by, line } => w.push(Record::Report {
                    n: stop.n,
                    by,
                    line,
                }),
                Action::Note { by, line } => w.push(Record::Note {
                    n: stop.n,
                    by,
                    line,
                }),
                Action::Snapshot(name) => {
                    link.snap(&name)?;
                    if let Some(s) = &session {
                        let (next_id, next_seq) = s.position();
                        snapshots.push(AgentPoint {
                            snapshot: name.clone(),
                            hello: hello_text(s),
                            next_id,
                            next_seq,
                        });
                    }
                    w.push(Record::Snap { n: stop.n, name });
                }
                Action::Engine(a) => {
                    link.engine(&a)?;
                    w.push(Record::Engine {
                        n: stop.n,
                        action: a,
                    });
                    if link.engine_cut() {
                        // The engine turned the workload's end into a power cut (cf=): the
                        // conversation ends here as the shell init's run does, and the recovery
                        // gets the ids the engine reads from the init's report lines. The
                        // controller's later actions at this stop belong to a VM that is gone.
                        // (the fake world's `w:` records, when the acknowledged line carries any,
                        // go to the recovery as the world, as the shell's oracle command did)
                        // (a `clock=` token, the first boot's clock with guest.clock_after_cut,
                        // is no id: the recovery reads it from the acked line, M202)
                        let (world, acked): (Vec<String>, Vec<String>) = acked_ids(&w.t)
                            .into_iter()
                            .filter(|x| !x.starts_with("clock="))
                            .partition(|x| x.starts_with("w:"));
                        let e = Ending::PowerCut {
                            acked,
                            failed: report_ids(&w.t, FAILED_PREFIX),
                            world,
                            // guest.outcomes_after_cut: the outcomes line next to the ids
                            outcomes: crate::schedule::outcomes_of_words(&report_ids(
                                &w.t,
                                crate::schedule::OUTCOMES_PREFIX,
                            )),
                        };
                        w.push(Record::End {
                            n: stop.n,
                            end: e.clone(),
                        });
                        link.cont()?;
                        return Ok(Finished {
                            ending: Some(e),
                            transcript: w.t,
                            result: String::new(),
                            snapshots,
                            last_stop: Some(stop),
                            console,
                            engine_verdict: None,
                            outputs: outs.finish(),
                            events: std::mem::take(&mut events),
                        });
                    }
                }
                Action::End(e) => {
                    // Milestone 568 (tentative number): the leak finder's verdict in place of an
                    // OK one; the transcript records it, so a replay gives it again
                    let e = match &e {
                        Ending::Verdict(v) => match link.amend_verdict(v) {
                            Some(nv) => {
                                w.push(Record::Report {
                                    n: stop.n,
                                    by: "leaks".into(),
                                    line: nv.clone(),
                                });
                                Ending::Verdict(nv)
                            }
                            None => e,
                        },
                        _ => e,
                    };
                    w.push(Record::End {
                        n: stop.n,
                        end: e.clone(),
                    });
                    ended = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = ended {
            let result = match &e {
                Ending::PowerCut { .. } => link.cut(&e)?,
                Ending::Reboot(_) => link.reboot(&e)?,
                Ending::AtSnapshot(_) if !opts.end_at_snapshot => String::new(),
                _ => link.end(&e)?,
            };
            return Ok(Finished {
                ending: Some(e),
                transcript: w.t,
                result,
                snapshots,
                last_stop: Some(stop),
                console,
                engine_verdict: None,
                outputs: outs.finish(),
                events: std::mem::take(&mut events),
            });
        }
        // Milestone 467: the controller would do nothing at the stops that bring nothing, and
        // neither would the runner (no reply to acknowledge, no sync; `before_step` and
        // `engine_ended` belong to links that keep `Link::cont`)
        if ctl.quiet() {
            link.cont_quiet()?;
        } else {
            link.cont()?;
        }
    }
}

fn check_offered(s: &Session, cmd: &Command) -> Result<(), RunError> {
    if !s.offers(cmd.name()) {
        return Err(RunError::Protocol(format!(
            "the agent does not offer the op {}",
            cmd.name()
        )));
    }
    // A field behind a feature (the freeze's netns, M131): an image built before the field was
    // added has an agent without it; the message says so and what to do.
    for f in cmd.features() {
        if !s.has_feature(f) {
            return Err(RunError::Protocol(
                hydo_agent_proto::session::missing_feature_message(f, &s.hello().agent),
            ));
        }
    }
    Ok(())
}
