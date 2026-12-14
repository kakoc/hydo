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

use hydo_agent_proto::msg::{Command, Event, Reply};
use std::collections::BTreeMap;
use std::path::Path;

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
}

impl Collector {
    /// A command the controller sent (before it is typed).
    pub(crate) fn sent(&mut self, id: u64, cmd: &Command) {
        match cmd {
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
    if outs.is_empty() {
        return;
    }
    let d = dir.join(format!("{prefix}commands"));
    if std::fs::create_dir_all(&d).is_err() {
        return;
    }
    for o in outs {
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
}
