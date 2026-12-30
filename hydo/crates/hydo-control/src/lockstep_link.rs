//! [`Link`] over the engines' lock-step protocol (`hydo_engine::lockstep`, M118/M119), with the
//! engine actions of agent images (M126): the end of the workload
//! ([`EngineAction::DiskFaultsOff`] = `DISKOFF`, which a `cf=` schedule's engine turns into the
//! power cut, [`Link::engine_cut`]) and the host's power cut ([`Ending::PowerCut`] = `CUT`; the
//! engine's next stop is the recovery VM's, restored from the host's S0 with the flushed data
//! disk). A verdict ending becomes `END <verdict>`; a snapshot ending ends the run with the
//! engine's own verdict.

use crate::control::{Ending, EngineAction, Seen, StopInfo, VTime, Why};
use crate::runner::{Link, LinkError, LinkNext};
use hydo_engine::lockstep::{self, Lockstep, Next, Phase, SnapAnswer, StopWhy};

pub struct LockstepLink<'a, 'b> {
    pub ls: &'b mut Lockstep<'a>,
    /// The phase of the last stop.
    pub phase: Option<Phase>,
    /// The last DISKOFF answered `cut=1`.
    cut: bool,
    /// Milestone 261: the last stop said that a `cf=` schedule's disk has lost power.
    dark: bool,
    /// The run's RESULT line, once the engine printed it.
    pub result: Option<hydo_engine::RunResult>,
    /// Milestone 406: the resource account, taken at each service's exit and at the verdict
    /// (docs/design/resource-account.md); None: not taken.
    pub account: Option<crate::resources::Taker>,
    /// The number of the last stop.
    last_n: u64,
    /// Milestone 568: the guest clock of the last stop.
    last_at: u64,
    /// Milestone 467: [`Link::cont_quiet`] says `QUIET` to the engine before `CONT`
    /// (`hydo_config::run::Control::quiet_stops`); off by default, and off for the rest of the
    /// run once the engine refused it (it reports every stop, or it is an older program).
    quiet: bool,
}

impl<'a, 'b> LockstepLink<'a, 'b> {
    pub fn new(ls: &'b mut Lockstep<'a>) -> LockstepLink<'a, 'b> {
        LockstepLink {
            ls,
            phase: None,
            cut: false,
            dark: false,
            result: None,
            account: None,
            last_n: 0,
            last_at: 0,
            quiet: false,
        }
    }

    /// With `QUIET` where the controller allows it (Milestone 467).
    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// With the resource account.
    pub fn with_account(mut self, t: Option<crate::resources::Taker>) -> Self {
        self.account = t;
        self
    }

    /// The conversation of the last stop as `hydo inspect start --at` names it.
    fn conv(&self) -> &'static str {
        match self.phase {
            Some(Phase::Boot) => "boot",
            Some(Phase::Recovery) => "recovery",
            _ => "run",
        }
    }
}

fn err(e: impl std::fmt::Display) -> LinkError {
    LinkError(e.to_string())
}

fn why(w: StopWhy) -> Why {
    match w {
        StopWhy::Start => Why::Start,
        StopWhy::Resume => Why::Resume,
        StopWhy::Cadence => Why::Cadence,
        StopWhy::Send => Why::Send,
        StopWhy::Marker => Why::Marker,
        StopWhy::Exit => Why::Exit,
        StopWhy::Hostcall => Why::Hostcall,
    }
}

impl Link for LockstepLink<'_, '_> {
    fn next_stop(&mut self) -> Result<LinkNext, LinkError> {
        match self.ls.next_stop().map_err(err)? {
            Next::Done(r) => {
                let line = r.line.clone();
                self.result = Some(r);
                Ok(LinkNext::Done(line))
            }
            Next::Stop(rep) => {
                // input still queued when the run moves to the recovery VM is discarded with the
                // old VM (the recovery conversation starts from S0's own agent state)
                let recovery_start =
                    rep.stop.phase == Phase::Recovery && rep.stop.why == StopWhy::Start;
                if !rep.dropped.is_empty() && !recovery_start {
                    return Err(LinkError(format!(
                        "the engine dropped sends {:?} outside a move to the recovery VM",
                        rep.dropped
                    )));
                }
                self.phase = Some(rep.stop.phase);
                self.dark = rep.stop.dark;
                self.last_n = rep.stop.n;
                self.last_at = rep.stop.at;
                Ok(LinkNext::Stop {
                    stop: StopInfo {
                        n: rep.stop.n,
                        at: rep.stop.at,
                        why: why(rep.stop.why),
                        seen: 0,
                    },
                    lines: rep
                        .events
                        .into_iter()
                        .map(|e: lockstep::Event| e.text)
                        .collect(),
                })
            }
        }
    }

    fn send(&mut self, at: VTime, bytes: &[u8]) -> Result<u64, LinkError> {
        Ok(self.ls.send(at, bytes).map_err(err)?.id())
    }

    fn ack(&mut self, send: u64) -> Result<(), LinkError> {
        self.ls.ack(send).map_err(err)?.map_err(LinkError)
    }

    fn snap(&mut self, name: &str) -> Result<(), LinkError> {
        match self.ls.snap(name, false).map_err(err)? {
            SnapAnswer::Taken { .. } => Ok(()),
            SnapAnswer::Refused(why) => Err(LinkError(format!("snapshot {name} refused: {why}"))),
        }
    }

    fn engine(&mut self, a: &EngineAction) -> Result<(), LinkError> {
        match a {
            EngineAction::DiskFaultsOff => {
                let d = self
                    .ls
                    .diskoff()
                    .map_err(err)?
                    .map_err(|e| LinkError(format!("the engine refused DISKOFF: {e}")))?;
                self.cut = d.cut;
                Ok(())
            }
            EngineAction::BadSectors(t) => self
                .ls
                .disk(t)
                .map_err(err)?
                .map(|_| ())
                .map_err(|e| LinkError(format!("the engine refused DISK: {e}"))),
            EngineAction::Dump(p) => self
                .ls
                .dump(p)
                .map_err(err)?
                .map(|_| ())
                .map_err(|e| LinkError(format!("the engine refused DUMP: {e}"))),
        }
    }

    fn engine_cut(&self) -> bool {
        self.cut
    }

    fn disk_dark(&self) -> bool {
        self.dark
    }

    fn account_progress(&self) -> Option<crate::resources::Progress> {
        self.account.as_ref().map(|t| t.progress())
    }

    fn timing(&mut self, tokens: &str) -> Result<(), LinkError> {
        self.ls
            .timing(tokens)
            .map_err(err)?
            .map(|_| ())
            .map_err(|e| LinkError(format!("the engine refused TIME: {e}")))
    }

    fn cont(&mut self) -> Result<(), LinkError> {
        self.ls.cont().map_err(err)
    }

    fn cont_quiet(&mut self) -> Result<(), LinkError> {
        if self.quiet && self.ls.quiet().map_err(err)?.is_err() {
            self.quiet = false;
        }
        self.ls.cont().map_err(err)
    }

    fn before_step(&mut self, stop: &StopInfo, seen: &[Seen]) -> Result<(), LinkError> {
        let conv = self.conv();
        if let Some(t) = self.account.as_mut() {
            for s in seen {
                if let Seen::Event(hydo_agent_proto::msg::Event::Exit(x)) = s {
                    t.exit(self.ls, conv, stop.n, x).map_err(err)?;
                }
            }
        }
        Ok(())
    }

    fn at_ops(&mut self, stop: &StopInfo, ops: u64) -> Result<(), LinkError> {
        let conv = self.conv();
        match self.account.as_mut() {
            Some(t) => t.ops(self.ls, conv, stop.n, stop.at, ops).map_err(err),
            None => Ok(()),
        }
    }

    fn amend_verdict(&mut self, v: &str) -> Option<String> {
        let conv = self.conv();
        let (n, at) = (self.last_n, self.last_at);
        let t = self.account.as_mut()?;
        // the reading after the faults healed and the commands ended, which confirms a growth;
        // a failed reading leaves it out, and the growth is then reported only
        let _ = t.settle(self.ls, conv, n, at);
        t.leak_verdict(v)
    }

    fn engine_ended(&mut self, stop: &StopInfo, paths: &[String]) -> Vec<(String, u64, Vec<u8>)> {
        let conv = self.conv();
        let at = hydo_results::RunPoint {
            point: format!("{conv}:{}", stop.n),
            conversation: conv.into(),
            stop: stop.n,
            at: Some(stop.at),
        };
        match self.account.as_mut() {
            Some(t) => t.at_engine_end(self.ls, paths, at),
            None => Vec::new(),
        }
    }

    fn end(&mut self, e: &Ending) -> Result<String, LinkError> {
        // Milestone 406: the resources at the stop where the verdict is given
        if let (Ending::Verdict(_), Some(t)) = (e, self.account.as_mut()) {
            let conv = match self.phase {
                Some(Phase::Boot) => "boot",
                Some(Phase::Recovery) => "recovery",
                _ => "run",
            };
            t.end(self.ls, conv, self.last_n).map_err(err)?;
        }
        let r = match e {
            Ending::Verdict(v) => self.ls.end(Some(v)).map_err(err)?,
            Ending::AtSnapshot(_) => self.ls.end(None).map_err(err)?,
            Ending::PowerCut { .. } => return self.cut(e),
            Ending::Reboot(_) => return self.reboot(e),
        };
        let line = r.line.clone();
        self.result = Some(r);
        Ok(line)
    }

    fn reboot(&mut self, _e: &Ending) -> Result<String, LinkError> {
        self.ls
            .reboot()
            .map_err(err)?
            .map_err(|e| LinkError(format!("the engine refused REBOOT: {e}")))?;
        Ok(String::new())
    }

    fn cut(&mut self, _e: &Ending) -> Result<String, LinkError> {
        self.ls
            .cut()
            .map_err(err)?
            .map_err(|e| LinkError(format!("the engine refused CUT: {e}")))?;
        Ok(String::new())
    }
}
