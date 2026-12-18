//! Every composed workload command's output, kept in the run's directory (Milestone 420).
//!
//! Before, a run kept the output of the commands that failed only (Milestone 348, read again by
//! the diagnosis's replay), so a passing run's commands could not be read: Mattermost's client
//! wrote an event per answer instead, to show the answers of its header changes. The host
//! controller already reads each command's output from the guest after the command ends (its
//! `HYDO-ASSERT` records and its last line), so the runner keeps what those reads answered: no
//! command reaches the guest for it and the control transcript does not change, so no
//! fingerprint and no `ctl=` moves.
//!
//! The files are `<prefix>commands/<entry>-<command>.log` (`<entry>` is the number of the
//! command's start, `i=` of its `HYDO-CMD start` line), each the last [`KEEP`] bytes of the
//! output, at most [`MAX_FILES`] per conversation (the last ones). A recovery boot's commands
//! are `recovery-<entry>-<command>.log`.
//!
//! Milestone 424: the outputs that the host reads anyway are kept too. An `eventually_` or
//! `finally_` command's is `end-<n>-<command>.log` (`<n>` is its number in the plan's table,
//! `i=e<n>`), a `first_` command's is `first-<n>-<command>.log` (`i=f<n>`; the host reads it
//! only when the command fails, so only a failing one is kept), and a check's (`checks/`, run
//! with its output in the answer) is `check-<check>.log`, its last evaluation. A check's output
//! is at most the 3,000 bytes the host asks for.
//!
//! Milestone 428: the services' logs that the host reads are kept too, the last [`KEEP`] bytes of
//! each, as `<prefix>logs/<service>.log` (a recovery boot's `recovery-<service>.log`): those the
//! error-log scan reads before every verdict (`errors:`, no command more), and those
//! `guest.violation_logs` reads after a verdict that is not OK.
//!
//! Milestone 463 (tentative number): a run whose verdict is not OK also keeps the agent's events
//! that the runner saw, `<prefix>agent-events.jsonl` ([`write_agent_events`]): on hvx the agent's
//! lines go over the host-call port, so the console has none of them, and the diagnosis replayed
//! the run to read them.

use hydo_agent_proto::msg::{Command, Event, Reply};
use std::collections::BTreeMap;
use std::path::Path;

/// Milestone 463 (tentative number): the file of a failed run's agent events, one JSON object per
/// line: `conversation`, `stop`, `at`, `line` (the agent's line without its sequence number), the
/// form in which a replay of `hydo inspect` keeps them.
pub const AGENT_EVENTS: &str = "agent-events.jsonl";

/// An agent event (an exit, the end of a command or a probe) or a refusal as the agent's own JSON
/// line, without its sequence number; None for anything else.
pub fn agent_event_json(s: &crate::control::Seen) -> Option<serde_json::Value> {
    use crate::control::Seen;
    use hydo_agent_proto::line::AgentLine;
    let text = match s {
        Seen::Event(ev @ (Event::Exit(_) | Event::Done(_) | Event::Probe(_))) => AgentLine::Event {
            v: hydo_agent_proto::msg::PROTO,
            seq: 0,
            ev: ev.clone(),
        }
        .encode(),
        Seen::Refused { error, .. } => AgentLine::Error(error.clone()).encode(),
        _ => return None,
    };
    let mut v: serde_json::Value = serde_json::from_str(&text).ok()?;
    if let Some(o) = v.as_object_mut() {
        o.remove("seq");
    }
    Some(v)
}

/// Whether a conversation ended with a verdict that is not OK, or the engine ended it.
pub fn failed(f: &crate::runner::Finished) -> bool {
    match &f.ending {
        Some(crate::control::Ending::Verdict(v)) => {
            !v.trim_start_matches("HYDO-ORACLE: ").starts_with("OK")
        }
        Some(_) => false,
        None => true,
    }
}

/// Milestone 463 (tentative number): the agent's events of the conversations `convs` ((the
/// conversation's name, its conversation)) into `<prefix>agent-events.jsonl` ([`AGENT_EVENTS`]).
/// The caller writes them for a failed run only ([`failed`]).
pub fn write_agent_events(dir: &Path, prefix: &str, convs: &[(&str, &crate::runner::Finished)]) {
    let mut s = String::new();
    for (c, f) in convs {
        for (st, v) in &f.events {
            let line = serde_json::json!({"conversation": c, "stop": st.n, "at": st.at, "line": v});
            s.push_str(&line.to_string());
            s.push('\n');
        }
    }
    if !s.is_empty() {
        let _ = std::fs::write(dir.join(format!("{prefix}{AGENT_EVENTS}")), s);
    }
}

/// The bytes kept of each command's output: its end.
pub const KEEP: usize = 16 * 1024;
/// The most files one conversation keeps.
pub const MAX_FILES: usize = 1000;

/// One command's output as the host read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdOutput {
    /// The number of the command's start in the run (`HYDO_CMD_ID`).
    pub entry: u64,
    /// The command's name (`HYDO_CMD`), or the check's (`HYDO_CHECK`).
    pub id: String,
    /// What ran (Milestone 424): `""` for a composed workload command, `first-`, `end-` (an
    /// `eventually_` or `finally_` command) or `check-`. It starts the file's name.
    pub kind: &'static str,
    /// The output's last [`KEEP`] bytes.
    pub data: Vec<u8>,
    /// How many bytes before them were left out.
    pub omitted: u64,
}

/// What the runner saw of the commands' outputs while the conversation ran.
#[derive(Default)]
pub(crate) struct Collector {
    /// output file -> (kind, entry, command), from the spawns of the composer's commands
    spawns: BTreeMap<String, (&'static str, u64, String)>,
    /// run command id -> the check it evaluates (Milestone 424)
    checks: BTreeMap<u64, String>,
    /// check -> (the number of its last evaluation, its output)
    check_out: BTreeMap<String, (u64, String)>,
    /// evaluations of checks so far
    evals: u64,
    /// read command id -> (output file, hex, from the start)
    reads: BTreeMap<u64, (String, bool, bool)>,
    /// output file -> the bytes read so far
    data: BTreeMap<String, Vec<u8>>,
    /// Milestone 428: a service's log file -> the service, from the services' spawns
    svc_logs: BTreeMap<String, String>,
    /// read command id -> (log file, hex, offset)
    log_reads: BTreeMap<u64, (String, bool, u64)>,
    /// log file -> (the offset of the first byte kept, the bytes read from there on)
    logs: BTreeMap<String, (u64, Vec<u8>)>,
}

impl Collector {
    /// Milestone 428: the services' logs (log file -> service) that the controller names
    /// ([`crate::control::Controller::service_logs`]). A service started in an earlier
    /// conversation (the boot before S1) has no spawn in this one, so its log is known only so.
    pub(crate) fn services(&mut self, logs: Vec<(String, String)>) {
        self.svc_logs.extend(logs);
    }

    /// Milestone 449: the services' log files this conversation knows.
    pub(crate) fn log_paths(&self) -> Vec<String> {
        self.svc_logs.keys().cloned().collect()
    }

    /// Milestone 449: the ends of the services' logs read from the state of the stop where the
    /// engine ended the run ((path, size, last bytes)). They are newer than any read before.
    pub(crate) fn engine_logs(&mut self, got: Vec<(String, u64, Vec<u8>)>) {
        for (path, size, data) in got {
            if data.is_empty() {
                continue;
            }
            let base = size.saturating_sub(data.len() as u64);
            self.logs.insert(path, (base, data));
        }
    }

    /// A command the controller sent (before it is typed).
    pub(crate) fn sent(&mut self, id: u64, cmd: &Command) {
        match cmd {
            // Milestone 428: a service's process: its handle is its name, and its output goes to
            // the log its environment names (HYDO_SVC, HYDO_LOG)
            Command::Spawn(s)
                if s.env
                    .iter()
                    .flatten()
                    .any(|v| v.strip_prefix("HYDO_SVC=") == Some(&s.h))
                    && s.stdout.as_ref().is_some_and(|o| {
                        s.env
                            .iter()
                            .flatten()
                            .any(|v| v.strip_prefix("HYDO_LOG=") == Some(o.as_str()))
                    }) =>
            {
                if let Some(o) = &s.stdout {
                    self.svc_logs.insert(o.clone(), s.h.clone());
                }
            }
            Command::Read(r) if self.svc_logs.contains_key(&r.path) => {
                self.log_reads.insert(
                    id,
                    (
                        r.path.clone(),
                        r.hex.unwrap_or(false),
                        r.offset.unwrap_or(0),
                    ),
                );
            }
            Command::Spawn(s) => {
                let Some((kind, entry)) = [("cmd:", ""), ("first:", "first-"), ("end:", "end-")]
                    .iter()
                    .find_map(|(h, k)| Some((*k, s.h.strip_prefix(h)?.parse::<u64>().ok()?)))
                else {
                    return;
                };
                let (Some(out), Some(env)) = (&s.stdout, &s.env) else {
                    return;
                };
                let Some(name) = env.iter().find_map(|v| v.strip_prefix("HYDO_CMD=")) else {
                    return;
                };
                self.data.remove(out);
                self.spawns
                    .insert(out.clone(), (kind, entry, name.to_string()));
            }
            Command::Run(r) => {
                // a composed plan's check names itself in HYDO_CHECK; a check of the folder's
                // checks/ runs as `exec '/hydo/checks/<name>'`
                let check = r
                    .env
                    .iter()
                    .flatten()
                    .find_map(|v| v.strip_prefix("HYDO_CHECK="))
                    .map(str::to_string)
                    .or_else(|| r.argv.iter().find_map(|a| check_in(a)));
                if let Some(c) = check {
                    self.checks.insert(id, c);
                }
            }
            Command::Read(r) if self.spawns.contains_key(&r.path) => {
                self.reads.insert(
                    id,
                    (
                        r.path.clone(),
                        r.hex.unwrap_or(false),
                        r.offset.unwrap_or(0) == 0,
                    ),
                );
            }
            _ => {}
        }
    }

    /// The agent's reply to command `id`.
    pub(crate) fn replied(&mut self, id: u64, body: &Reply) {
        let Reply::Read(r) = body else { return };
        if let Some((path, hex, offset)) = self.log_reads.remove(&id) {
            let bytes = if hex {
                unhex(&r.data)
            } else {
                r.data.as_bytes().to_vec()
            };
            let e = self.logs.entry(path).or_insert((offset, Vec::new()));
            // a read that goes on where the last one ended adds to it; any other starts anew
            if e.0 + e.1.len() as u64 != offset {
                *e = (offset, Vec::new());
            }
            e.1.extend_from_slice(&bytes);
            return;
        }
        let Some((path, hex, start)) = self.reads.remove(&id) else {
            return;
        };
        let bytes = if hex {
            unhex(&r.data)
        } else {
            r.data.as_bytes().to_vec()
        };
        let buf = self.data.entry(path).or_default();
        if start {
            buf.clear();
        }
        buf.extend_from_slice(&bytes);
    }

    /// An event of the agent: the end of a check's run, with its output (Milestone 424).
    pub(crate) fn event(&mut self, ev: &Event) {
        let Event::Done(d) = ev else { return };
        let Some(c) = self.checks.remove(&d.id) else {
            return;
        };
        self.evals += 1;
        self.check_out.insert(c, (self.evals, d.out.clone()));
    }

    /// The outputs read, in the order of their commands' starts.
    pub(crate) fn finish(self) -> Vec<CmdOutput> {
        let mut v: Vec<CmdOutput> = self
            .spawns
            .into_iter()
            .filter_map(|(path, (kind, entry, id))| {
                let d = self.data.get(&path)?;
                let cut = d.len().saturating_sub(KEEP);
                Some(CmdOutput {
                    entry,
                    id,
                    kind,
                    data: d[cut..].to_vec(),
                    omitted: cut as u64,
                })
            })
            .collect();
        let rank = |k: &str| match k {
            "first-" => 0,
            "" => 1,
            "end-" => 2,
            _ => 3,
        };
        v.sort_by_key(|o| (rank(o.kind), o.entry));
        let mut checks: Vec<CmdOutput> = self
            .check_out
            .into_iter()
            .map(|(id, (n, out))| CmdOutput {
                entry: n,
                id,
                kind: "check-",
                data: out.into_bytes(),
                omitted: 0,
            })
            .collect();
        checks.sort_by_key(|o| o.entry);
        v.extend(checks);
        let extra = v.len().saturating_sub(MAX_FILES);
        v.drain(..extra);
        // Milestone 428: the services' logs, by service
        let mut logs: Vec<CmdOutput> = self
            .logs
            .iter()
            .filter(|(_, (_, d))| !d.is_empty())
            .filter_map(|(path, (base, d))| {
                let svc = self.svc_logs.get(path)?;
                let cut = d.len().saturating_sub(KEEP);
                Some(CmdOutput {
                    entry: 0,
                    id: svc.clone(),
                    kind: "log-",
                    data: d[cut..].to_vec(),
                    omitted: base + cut as u64,
                })
            })
            .collect();
        logs.sort_by(|a, b| a.id.cmp(&b.id));
        v.extend(logs);
        v
    }
}

/// The check that a shell text runs from the folder's `checks/` (`exec '/hydo/checks/<name>'`).
fn check_in(a: &str) -> Option<String> {
    let rest = a.split("/hydo/checks/").nth(1)?;
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
        .collect();
    (!name.is_empty()).then_some(name)
}

fn unhex(s: &str) -> Vec<u8> {
    s.as_bytes()
        .chunks(2)
        .filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
        .collect()
}

/// Write `outs` into `dir` (`<prefix>commands/`), each file named with `pre` before it (`""`,
/// or `recovery-`).
pub fn write(dir: &Path, prefix: &str, pre: &str, outs: &[CmdOutput]) {
    write_logs(dir, prefix, pre, outs);
    let cmds: Vec<&CmdOutput> = outs.iter().filter(|o| o.kind != "log-").collect();
    if cmds.is_empty() {
        return;
    }
    let d = dir.join(format!("{prefix}commands"));
    if std::fs::create_dir_all(&d).is_err() {
        return;
    }
    for o in cmds {
        let name: String =
            o.id.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || "._-".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
        let mut body = Vec::new();
        if o.omitted > 0 {
            body.extend_from_slice(
                format!(
                    "[hydo: the first {} bytes of the output left out]\n",
                    o.omitted
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(&o.data);
        let file = if o.kind == "check-" {
            format!("{pre}check-{name}.log")
        } else {
            format!("{pre}{}{}-{name}.log", o.kind, o.entry)
        };
        let _ = std::fs::write(d.join(file), body);
    }
}

/// Milestone 428: the services' logs of `outs` into `<prefix>logs/<pre><service>.log`.
fn write_logs(dir: &Path, prefix: &str, pre: &str, outs: &[CmdOutput]) {
    let logs: Vec<&CmdOutput> = outs.iter().filter(|o| o.kind == "log-").collect();
    if logs.is_empty() {
        return;
    }
    let d = dir.join(format!("{prefix}logs"));
    if std::fs::create_dir_all(&d).is_err() {
        return;
    }
    for o in logs {
        let mut body = Vec::new();
        if o.omitted > 0 {
            body.extend_from_slice(
                format!(
                    "[hydo: the first {} bytes of the log left out]\n",
                    o.omitted
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(&o.data);
        let _ = std::fs::write(d.join(format!("{pre}{}.log", o.id)), body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_agent_proto::msg::{Read, ReadOk, Spawn};

    fn spawn(entry: u64, id: &str, out: &str) -> Command {
        Command::Spawn(Spawn {
            h: format!("cmd:{entry}"),
            argv: vec!["sh".into()],
            env: Some(vec![
                format!("HYDO_CMD={id}"),
                format!("HYDO_CMD_ID={entry}"),
            ]),
            cwd: None,
            uid: None,
            gid: None,
            netns: None,
            stdout: Some(out.into()),
            stderr: Some(out.into()),
            append: None,
            kill_after_ms: None,
        })
    }

    fn read(path: &str, offset: Option<u64>) -> Command {
        Command::Read(Read {
            path: path.into(),
            offset,
            max: 3,
            hex: None,
        })
    }

    fn ok(data: &str, eof: bool) -> Reply {
        Reply::Read(ReadOk {
            data: data.into(),
            size: 0,
            eof,
        })
    }

    /// The reads of a command's output, in chunks, make its output; the reads of other files,
    /// and a spawn of a service, are not kept.
    #[test]
    fn the_reads_of_each_commands_output_are_kept() {
        let mut c = Collector::default();
        c.sent(
            1,
            &spawn(7, "parallel_driver_post", "/tmp/hydo/compose/log.7"),
        );
        c.sent(2, &read("/tmp/hydo/compose/log.7", None));
        c.replied(2, &ok("abc", false));
        c.sent(3, &read("/tmp/hydo/other.log", None));
        c.replied(3, &ok("not kept", true));
        c.sent(4, &read("/tmp/hydo/compose/log.7", Some(3)));
        c.replied(4, &ok("def\n", true));
        let mut svc = spawn(1, "x", "/tmp/hydo/db.log");
        if let Command::Spawn(s) = &mut svc {
            s.h = "db".into();
        }
        c.sent(5, &svc);
        let outs = c.finish();
        assert_eq!(
            outs,
            [CmdOutput {
                entry: 7,
                id: "parallel_driver_post".into(),
                kind: "",
                data: b"abcdef\n".to_vec(),
                omitted: 0
            }]
        );
        let dir = std::env::temp_dir().join(format!("hydo-outputs-{}", std::process::id()));
        write(&dir, "", "", &outs);
        let got = std::fs::read_to_string(dir.join("commands/7-parallel_driver_post.log")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got, "abcdef\n");
    }

    /// Milestone 428: the reads of a service's log (the spawn whose handle is the service named
    /// by its HYDO_SVC and whose output is its HYDO_LOG) are kept as `logs/<service>.log`: the
    /// last [`KEEP`] bytes of a read that starts in the middle, with what was left out; a
    /// workload spawn that carries the last service's variables is not a service.
    #[test]
    fn the_reads_of_a_services_log_are_kept() {
        let svc = |h: &str, log: &str| {
            Command::Spawn(Spawn {
                h: h.into(),
                argv: vec!["sh".into()],
                env: Some(vec![format!("HYDO_LOG={log}"), "HYDO_SVC=web".into()]),
                cwd: None,
                uid: None,
                gid: None,
                netns: None,
                stdout: Some(log.into()),
                stderr: Some(log.into()),
                append: None,
                kill_after_ms: None,
            })
        };
        let mut c = Collector::default();
        c.sent(1, &svc("web", "/tmp/hydo/web.log"));
        c.sent(2, &svc("workload", "/tmp/hydo/workload.log"));
        // the size probe, then two hex chunks from byte 100 on
        c.sent(3, &read("/tmp/hydo/web.log", None));
        c.replied(3, &ok("", false));
        c.sent(4, &read("/tmp/hydo/web.log", Some(100)));
        c.replied(4, &ok("cr", false));
        c.sent(5, &read("/tmp/hydo/workload.log", None));
        c.replied(5, &ok("not a service", true));
        let mut hex = Collector::default();
        hex.sent(1, &svc("web", "/tmp/hydo/web.log"));
        let r = |off: u64| {
            Command::Read(Read {
                path: "/tmp/hydo/web.log".into(),
                offset: Some(off),
                max: 1500,
                hex: Some(true),
            })
        };
        hex.sent(2, &r(100));
        hex.replied(2, &ok("6372", false));
        hex.sent(3, &r(102));
        hex.replied(3, &ok("6173680a", true));
        let outs = hex.finish();
        assert_eq!(
            outs,
            [CmdOutput {
                entry: 0,
                id: "web".into(),
                kind: "log-",
                data: b"crash\n".to_vec(),
                omitted: 100
            }]
        );
        let o = c.finish();
        assert_eq!(o.len(), 1, "the workload's log is not a service's: {o:?}");
        assert_eq!((o[0].data.as_slice(), o[0].omitted), (&b"cr"[..], 100));
        let dir = std::env::temp_dir().join(format!("hydo-outputs-logs-{}", std::process::id()));
        write(&dir, "", "recovery-", &outs);
        let got = std::fs::read_to_string(dir.join("logs/recovery-web.log")).unwrap();
        let cmds = dir.join("commands").exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            got,
            "[hydo: the first 100 bytes of the log left out]\ncrash\n"
        );
        assert!(!cmds, "no commands folder without commands");
        // a whole log read from its start (the error-log scan's reads) is kept whole
        let mut whole = Collector::default();
        whole.sent(1, &svc("web", "/tmp/hydo/web.log"));
        whole.sent(2, &read("/tmp/hydo/web.log", None));
        whole.replied(2, &ok("abc", false));
        whole.sent(3, &read("/tmp/hydo/web.log", Some(3)));
        whole.replied(3, &ok("def", true));
        let o = whole.finish();
        assert_eq!((o[0].data.as_slice(), o[0].omitted), (&b"abcdef"[..], 0));
        // a service started in an earlier conversation: the controller names its log
        let mut named = Collector::default();
        named.services(vec![("/tmp/hydo/db.log".into(), "db".into())]);
        named.sent(1, &read("/tmp/hydo/db.log", Some(7)));
        named.replied(1, &ok("crash", true));
        let o = named.finish();
        assert_eq!((o[0].id.as_str(), o[0].omitted), ("db", 7));
    }

    /// An output longer than [`KEEP`] keeps its end and says how much it left out.
    #[test]
    fn a_long_output_keeps_its_end() {
        let mut c = Collector::default();
        c.sent(1, &spawn(1, "first_load", "/c/log.1"));
        c.sent(2, &read("/c/log.1", None));
        let long = "x".repeat(KEEP) + "the end";
        c.replied(2, &ok(&long, true));
        let outs = c.finish();
        assert_eq!(outs[0].omitted, 7);
        assert!(outs[0].data.ends_with(b"the end"));
        assert_eq!(outs[0].data.len(), KEEP);
    }

    /// Milestone 424: a failing `first_` command's output (read for its error), the output of an
    /// `eventually_` command, and a check's last output are kept beside the workload's.
    #[test]
    fn setup_end_and_check_outputs_are_kept() {
        use hydo_agent_proto::msg::{Done, Run};
        let mut c = Collector::default();
        let mut first = spawn(0, "first_init", "/c/log.f0");
        let mut end = spawn(0, "eventually_probe", "/c/log.e2");
        if let (Command::Spawn(f), Command::Spawn(e)) = (&mut first, &mut end) {
            f.h = "first:0".into();
            e.h = "end:2".into();
        }
        c.sent(1, &first);
        c.sent(2, &read("/c/log.f0", None));
        c.replied(2, &ok("probe 1 s: duplicate\n", true));
        c.sent(3, &spawn(5, "parallel_driver_upload", "/c/log.5"));
        c.sent(4, &end);
        c.sent(5, &read("/c/log.e2", None));
        c.replied(5, &ok("gone\n", true));
        let run = |env: Option<Vec<String>>| {
            Command::Run(Run {
                argv: vec!["sh".into()],
                env,
                cwd: None,
                uid: None,
                gid: None,
                netns: None,
                capture: None,
                kill_after_ms: None,
            })
        };
        let done = |id: u64, out: &str| {
            Event::Done(Done {
                id,
                status: 0,
                sig: None,
                timed_out: None,
                out: out.into(),
                out_len: out.len() as u64,
            })
        };
        for (id, out) in [(6, "first\n"), (7, "last\n")] {
            c.sent(id, &run(Some(vec!["HYDO_CHECK=serves".into()])));
            c.event(&done(id, out));
        }
        // a run that is no check
        c.sent(8, &run(None));
        c.event(&done(8, "not kept"));
        // a check of the folder's checks/ (Paperless's eventually_serves)
        let mut folder = run(None);
        if let Command::Run(r) = &mut folder {
            r.argv = vec![
                "/bin/busybox".into(),
                "sh".into(),
                "-c".into(),
                ". /etc/hydo/prelude.sh; exec '/hydo/checks/eventually_serves'".into(),
            ];
        }
        c.sent(9, &folder);
        c.event(&done(9, "serves\n"));
        let outs = c.finish();
        let names: Vec<(&str, u64, &str)> = outs
            .iter()
            .map(|o| (o.kind, o.entry, o.id.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("first-", 0, "first_init"),
                ("end-", 2, "eventually_probe"),
                ("check-", 2, "serves"),
                ("check-", 3, "eventually_serves")
            ]
        );
        let dir = std::env::temp_dir().join(format!("hydo-outputs-m424-{}", std::process::id()));
        write(&dir, "", "recovery-", &outs);
        let read_back = |f: &str| std::fs::read_to_string(dir.join("commands").join(f)).unwrap();
        assert_eq!(
            read_back("recovery-first-0-first_init.log"),
            "probe 1 s: duplicate\n"
        );
        assert_eq!(read_back("recovery-end-2-eventually_probe.log"), "gone\n");
        assert_eq!(read_back("recovery-check-serves.log"), "last\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 463 (tentative number): an exit and a refusal are kept as the agent's lines
    /// without their numbers, a reply is not; the file has one line per event with its stop.
    #[test]
    fn a_failed_runs_agent_events_are_kept() {
        use crate::control::{Seen, StopInfo, Why};
        use hydo_agent_proto::msg::Exit;
        let exit = Seen::Event(Event::Exit(Exit {
            h: "rails".into(),
            id: 10,
            status: 1,
            sig: None,
            timed_out: None,
        }));
        let v = agent_event_json(&exit).unwrap();
        assert_eq!(v["ev"], "exit");
        assert_eq!(v["h"], "rails");
        assert!(v.get("seq").is_none(), "{v}");
        assert_eq!(agent_event_json(&Seen::Console("x".into())), None);
        let stop = StopInfo {
            n: 7,
            at: 99,
            why: Why::Hostcall,
            seen: 3,
        };
        let header = crate::transcript::Header {
            controller: "test".into(),
            conversation: "boot".into(),
            schedule: None,
            cadence: "default".into(),
            start: "boot".into(),
        };
        let f = crate::runner::Finished {
            ending: Some(crate::control::Ending::Verdict(
                "HYDO-ORACLE: ERROR service start (rails)".into(),
            )),
            transcript: crate::transcript::Transcript::new(header),
            result: String::new(),
            snapshots: Vec::new(),
            last_stop: None,
            console: Vec::new(),
            engine_verdict: None,
            outputs: Vec::new(),
            events: vec![(stop, v)],
        };
        assert!(failed(&f));
        let dir = std::env::temp_dir().join(format!("hydo-agent-events-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_agent_events(&dir, "worker-0.", &[("boot", &f)]);
        let t = std::fs::read_to_string(dir.join("worker-0.agent-events.jsonl")).unwrap();
        let line: serde_json::Value = serde_json::from_str(t.trim()).unwrap();
        assert_eq!(line["conversation"], "boot");
        assert_eq!(
            (line["stop"].as_u64(), line["at"].as_u64()),
            (Some(7), Some(99))
        );
        assert_eq!(line["line"]["ev"], "exit");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
