//! Why a run failed (docs/design/inspect.md "Part A: the diagnosis").
//!
//! Two layers. [`host`] reads only what the run left (the transcripts, the engine's consoles with
//! the agent's own events, the result document), so it costs nothing and runs for every failed
//! `hydo run`. [`evidence`] replays the run to the stop where the verdict was given (live, on a
//! fresh engine, with the run's directory only read) and reads in the guest what the host never
//! sees: each service's log, the readiness check's own output, the kernel's messages, the
//! processes and the memory. Neither touches the recorded run: the fingerprints and transcripts
//! were written before, and the replay is a separate engine run.

use super::drive::{Conv, Recorded, Taker, Target};
use super::timeline::{agent_events, kernel_worth, sends, signal_name, AgentEv};
use super::work::{FileReq, Work};
use super::{env, netns_of, run_point, Args, Problem};
use crate::ctx::Ctx;
use hydo_control::{Ending, Out, Plan, Seen, StopInfo};
use hydo_results::{Diagnosis, DiagnosisDoc, Evidence, ProbeEnd, ProcessEnd, RunPoint};
use serde_json::Value;
use std::path::Path;

/// The service a verdict names: `ERROR service start (S)`, `ERROR S restart failed`,
/// `ERROR restart after the faults (S)`, and the violations of a service that did not start
/// again: `VIOLATION service cannot recover (committed data unrecoverable) (S)` (the recovery
/// boot after a power cut) and `VIOLATION service cannot recover after the faults (S)`, and a
/// service that stopped on its own: `VIOLATION service stopped in a run without faults (S)`, and a
/// service that did not start on its new version (`U=`, Milestone 238): `VIOLATION
/// [upgrade.started] S did not start on version V before step N (it ran W)`.
pub fn verdict_service(v: &str) -> Option<String> {
    let v = v.trim_start_matches("HYDO-ORACLE: ");
    if v.starts_with("VIOLATION service cannot recover")
        || v.starts_with("VIOLATION service stopped in a run without faults")
    {
        let r = v.strip_suffix(')')?;
        let (_, s) = r.rsplit_once(" (")?;
        return (!s.is_empty() && !s.contains(' ')).then(|| s.to_string());
    }
    if let Some(r) = v.strip_prefix("ERROR service start (") {
        return r.split(')').next().map(str::to_string);
    }
    // Milestone 238: `VIOLATION [upgrade.started] S did not start on version V before step N`
    if let Some(r) = v.strip_prefix("VIOLATION [upgrade.started] ") {
        return r
            .split_once(" did not start on version ")
            .map(|(s, _)| s.to_string());
    }
    if let Some(r) = v.strip_prefix("ERROR restart after the faults (") {
        return r.split(')').next().map(str::to_string);
    }
    if let Some(r) = v.strip_prefix("ERROR ") {
        if let Some(s) = r.strip_suffix(" restart failed") {
            return Some(s.to_string());
        }
        // Milestone 355: a storage fault's restart says why it was restarted (`ERROR S restart
        // failed (after its power loss)`, `(its files were corrupted)`)
        if let Some((s, why)) = r.split_once(" restart failed (") {
            if why.ends_with(')') && !s.is_empty() && !s.contains(' ') {
                return Some(s.to_string());
            }
        }
    }
    None
}

/// Milestone 355: why a storage fault restarted the service a verdict names: the words in the
/// parentheses of `ERROR S restart failed (after its power loss)`.
fn restart_reason(v: &str) -> Option<&str> {
    let r = v
        .trim_start_matches("HYDO-ORACLE: ")
        .strip_prefix("ERROR ")?;
    let (_, why) = r.split_once(" restart failed (")?;
    why.strip_suffix(')')
}

fn ram_mib(rec: &Recorded) -> u64 {
    rec.doc
        .engine
        .as_ref()
        .and_then(|e| e.ram_mib)
        .unwrap_or(1024)
}

fn point(rec: &Recorded, a: &AgentEv) -> Option<RunPoint> {
    a.stop.map(|s| {
        run_point(
            rec,
            Target {
                conv: a.conv,
                stop: s,
            },
        )
    })
}

/// Process ends of the agent events, with whether hydo sent the signal itself.
fn process_ends(rec: &Recorded, evs: &[AgentEv]) -> Vec<ProcessEnd> {
    let mut out = Vec::new();
    for a in evs.iter().filter(|a| a.kind == "exit" || a.kind == "done") {
        let u = |k: &str| a.json.get(k).and_then(Value::as_u64);
        let status = u("status").unwrap_or(0);
        if status == 0 {
            continue;
        }
        let cmds = sends_seen(rec, a.conv);
        let id = u("id").unwrap_or(0);
        let sent = cmds.get(&id);
        let handle = a
            .json
            .get("h")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("command {id}"));
        let sig = u("sig");
        // did the host send that signal to this handle (a kill, the end of a check)?
        let h = a.json.get("h").and_then(Value::as_str);
        let by_hydo = sig.map(|s| {
            let name = signal_name(s);
            cmds.values().any(|c| {
                c.op == "signal"
                    && c.h.as_deref() == h
                    && c.json.get("sig").and_then(Value::as_str) == Some(name)
            }) || (a.kind == "done"
                && a.json.get("timed_out").and_then(Value::as_bool) == Some(true))
                || (s == 9 && h.is_some_and(|h| killed_by_hydo(rec, a.conv, h)))
        });
        out.push(ProcessEnd {
            handle,
            command: sent.map(|s| s.text.clone()).filter(|t| !t.is_empty()),
            status,
            signal: sig,
            signal_name: sig.map(|s| signal_name(s).to_string()),
            timed_out: a.json.get("timed_out").and_then(Value::as_bool),
            signal_by_hydo: by_hydo,
            output: a
                .json
                .get("out")
                .and_then(Value::as_str)
                .filter(|o| !o.trim().is_empty())
                .map(str::to_string),
            at: point(rec, a),
        });
    }
    out
}

/// Milestone 374: whether the controller's notes say that hydo killed the service `h` itself
/// without a signal command of the host: a `kill-now-<svc>` reaction kills from a relay in the
/// guest, and a pause or kill of threads from a script there. Each such kill leaves a note
/// `hydo-ob: KILLED <svc> ...` (the K=, X=, G= and reaction kills too). Before this, the diagnosis
/// called the relay's SIGKILL the kernel's out-of-memory killer (Garnet, open item 192).
fn killed_by_hydo(rec: &Recorded, conv: Conv, h: &str) -> bool {
    let Some(t) = rec.transcript(conv) else {
        return false;
    };
    let head = format!("hydo-ob: KILLED {h} ");
    t.records.iter().any(|r| {
        matches!(r, hydo_control::transcript::Record::Note { line, .. }
            if line.starts_with(&head) || line.trim_end() == head.trim_end())
    })
}

/// What the diagnosis knows about the guest's machine: its RAM in MiB, the engine (`hvx`, `kvm`
/// or `hvm`) and the CPU level (`v2`, `v3`).
#[derive(Clone, Debug)]
struct Guest {
    ram: u64,
    backend: String,
    cpu: String,
}

impl Guest {
    fn of(rec: &Recorded) -> Guest {
        let e = rec.doc.engine.as_ref();
        Guest {
            ram: ram_mib(rec),
            backend: e
                .and_then(|e| e.backend.clone())
                .unwrap_or_else(|| rec.backend.clone()),
            cpu: e.and_then(|e| e.cpu.clone()).unwrap_or_else(|| "v2".into()),
        }
    }

    fn x86(&self) -> bool {
        self.backend != "hvm"
    }
}

/// Milestone 422: CPU features a program's output may name, each with the lowest `guest.cpu`
/// level of hvx and KVM that lists it (None: no level does). The words are matched whole, case
/// and all, longest first; `AVX` is not matched inside `AVX2` or `AVX-512`.
const CPU_FEATURES: [(&[&str], &str, Option<&str>); 11] = [
    (&["AVX-512", "AVX512"], "AVX-512", None),
    (&["PCLMULQDQ", "PCLMUL"], "PCLMULQDQ", None),
    (&["AES-NI", "AESNI", "AES"], "AES-NI", None),
    (&["RDRAND"], "RDRAND", None),
    (&["RDSEED"], "RDSEED", None),
    (&["ADX"], "ADX", None),
    (&["AVX2"], "AVX2", Some("v3")),
    (&["AVX"], "AVX", Some("v3")),
    (&["FMA", "FMA3"], "FMA", Some("v3")),
    (&["BMI1", "BMI2", "BMI"], "BMI1 and BMI2", Some("v3")),
    (
        &["SSE4.2", "SSE 4.2", "SSE4_2", "POPCNT"],
        "SSE4.2 and POPCNT",
        Some("v2"),
    ),
];

/// The CPU features that `text` names, in the table's order (each once).
fn cpu_features(text: &str) -> Vec<(&'static str, Option<&'static str>)> {
    let word_at = |i: usize, w: &str| {
        let before = text[..i].chars().next_back();
        let after = text[i + w.len()..].chars().next();
        let edge = |c: Option<char>| {
            c.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        };
        edge(before) && edge(after)
    };
    let mut out = Vec::new();
    for (words, name, level) in CPU_FEATURES {
        let hit = words
            .iter()
            .any(|w| text.match_indices(w).any(|(i, _)| word_at(i, w)));
        if hit {
            out.push((name, level));
        }
    }
    out
}

/// Milestone 422: what a CPU-shaped failure says, from its process's output and the guest's
/// CPU: the features the output names that the guest's CPU level lacks, and what to set.
fn cpu_words(p: &ProcessEnd, g: &Guest) -> Option<String> {
    let out = p.output.as_deref().unwrap_or("");
    let lacks: Vec<(&str, Option<&str>)> = cpu_features(out)
        .into_iter()
        .filter(|(_, lv)| match lv {
            None => true,
            Some(l) => *l == "v3" && g.cpu != "v3",
        })
        .collect();
    if !g.x86() {
        return None;
    }
    if lacks.is_empty() {
        return None;
    }
    let names: Vec<&str> = lacks.iter().map(|(n, _)| *n).collect();
    let v3_fixes = lacks.iter().all(|(_, l)| l.is_some());
    Some(if v3_fixes {
        format!(
            "its output names {}, which the guest's CPU lacks at `guest.cpu: {}`: set `guest.cpu: \
             v3` in hydo.yaml",
            names.join(", "),
            g.cpu
        )
    } else {
        format!(
            "its output names {}, which hydo's guest CPU on {} lacks at every `guest.cpu` level \
             (v3 lists AVX, AVX2, FMA, F16C, BMI1, BMI2, LZCNT and MOVBE, and no AVX-512, \
             PCLMULQDQ, AES-NI, RDRAND, RDSEED or ADX; open item 223): the program needs a build \
             without it, or its CPU check skipped",
            names.join(", "),
            g.backend
        )
    })
}

fn likely_of(p: &ProcessEnd, g: &Guest) -> Option<String> {
    let ram = g.ram;
    // Milestone 422: an illegal instruction is almost always one the guest's CPU does not have
    if p.signal == Some(4) {
        let why = if !g.x86() {
            "an instruction the Mac engine's arm64 guest CPU does not have, or the program's own \
             trap"
                .to_string()
        } else if g.cpu != "v3" {
            "an instruction the guest's CPU does not have: the default `guest.cpu: v2` (x86-64-v2) \
             has no AVX or AVX2, and a program built for x86-64-v3 stops so. Set `guest.cpu: v3` \
             in hydo.yaml"
                .to_string()
        } else {
            format!(
                "an instruction the guest's CPU does not have, or the program's own trap after a \
                 CPU check: on {} `guest.cpu: v3` lists AVX, AVX2, FMA, F16C, BMI1, BMI2, LZCNT \
                 and MOVBE, and no AVX-512, PCLMULQDQ, AES-NI, RDRAND, RDSEED or ADX (open item \
                 223)",
                g.backend
            )
        };
        let mut t = format!(
            "{} died of SIGILL (an illegal instruction): {why}",
            p.handle
        );
        if let Some(c) = cpu_words(p, g) {
            t.push_str("; ");
            t.push_str(&c);
        }
        return Some(t);
    }
    if let Some(c) = cpu_words(p, g) {
        // a program that checks the CPU itself and stops with a message (ScyllaDB: "Scylla
        // requires a processor with SSE 4.2 and PCLMUL support")
        let lower = p.output.as_deref().unwrap_or("").to_ascii_lowercase();
        if lower.contains("cpu") || lower.contains("processor") || lower.contains("instruction") {
            return Some(format!("{} stopped at a CPU check: {c}", p.handle));
        }
    }
    match (p.signal, p.status) {
        (Some(9), _) if p.signal_by_hydo != Some(true) => Some(format!(
            "{} was killed by SIGKILL, which hydo did not send: in a guest with {ram} MiB of RAM \
             that is almost always the kernel's out-of-memory killer (raise guest.ram_mib, or \
             look at `dmesg` and the processes' memory: hydo inspect diagnose --evidence)",
            p.handle
        )),
        (Some(11), _) => Some(format!("{} crashed (SIGSEGV, a segmentation fault)", p.handle)),
        (Some(6), _) => Some(format!("{} aborted itself (SIGABRT: an assertion or a fatal error of its own)", p.handle)),
        (Some(7), _) => Some(format!("{} died of SIGBUS (often a file it had mapped got shorter, or a full tmpfs)", p.handle)),
        (None, 127) => Some(format!(
            "{} exited with status 127: a program it runs was not found (not in the image, or not on PATH)",
            p.handle
        )),
        (None, 126) => Some(format!(
            "{} exited with status 126: a program it runs is not executable",
            p.handle
        )),
        _ => None,
    }
}

/// The diagnosis from the run's own files (no VM). None for a passing run.
pub fn host(rec: &Recorded) -> Option<Diagnosis> {
    host_from(rec, agent_events(rec))
}

/// [`host`] from the given agent events.
fn host_from(rec: &Recorded, evs: Vec<AgentEv>) -> Option<Diagnosis> {
    let v = rec.doc.verdict.text.clone();
    let kind = rec.doc.verdict.kind.as_str();
    if kind == "ok" {
        return None;
    }
    let end = rec.end();
    let mut d = Diagnosis {
        verdict_at: end.map(|t| run_point(rec, t)),
        evidence_status: "not-collected".into(),
        ..Diagnosis::default()
    };
    let guest = Guest::of(rec);
    let exits = process_ends(rec, &evs);
    d.kernel = evs
        .iter()
        .filter(|a| a.kind == "kernel" && kernel_worth(&a.text))
        .map(|a| a.text.clone())
        .collect();
    let svc = verdict_service(&v);
    d.service = svc.clone();
    let conv = end.map(|t| t.conv).unwrap_or(Conv::Run);
    let core = v.trim_start_matches("HYDO-ORACLE: ").to_string();
    if let Some(s) = &svc {
        // the service's last start: its setup, its process, its readiness check
        let cmds = sends(rec, conv);
        let last_spawn = cmds
            .iter()
            .rev()
            .find(|(_, c)| c.op == "spawn" && c.h.as_deref() == Some(s))
            .map(|(id, _)| *id);
        let setup_fail = exits
            .iter()
            .rev()
            .find(|p| p.handle == format!("setup:{s}"))
            .cloned();
        let svc_exit = exits
            .iter()
            .rev()
            .find(|p| {
                p.handle == *s
                    && p.at.as_ref().map(|x| x.conversation.as_str()) == Some(conv.name())
            })
            .cloned();
        // Milestone 556 (tentative number): every readiness check of the service's last start
        // (after its last spawn). A check with `ready_while_output:` goes on a minute at a time
        // while the service's output grows, and the summary named only the last minute: Pretix's
        // clean run waited 960 s and its diagnosis said "did not pass in 60 s (60 tries)"
        let checks: Vec<&AgentEv> = evs
            .iter()
            .filter(|a| {
                let id = a.json.get("id").and_then(Value::as_u64).unwrap_or(0);
                a.kind == "probe"
                    && a.conv == conv
                    && last_spawn.is_none_or(|sp| id > sp)
                    && cmds
                        .get(&id)
                        .and_then(|c| c.json.get("alive").and_then(Value::as_str))
                        == Some(s.as_str())
            })
            .collect();
        let probe = checks.last().copied().or_else(|| {
            evs.iter().rev().find(|a| {
                a.kind == "probe"
                    && a.conv == conv
                    && cmds
                        .get(&a.json.get("id").and_then(Value::as_u64).unwrap_or(0))
                        .and_then(|c| c.json.get("alive").and_then(Value::as_str))
                        == Some(s.as_str())
            })
        });
        let deadline_of = |a: &AgentEv| {
            cmds.get(&a.json.get("id").and_then(Value::as_u64).unwrap_or(0))
                .and_then(|c| c.json.get("deadline_ms").and_then(Value::as_u64))
                .map(|ms| ms / 1000)
        };
        // the checks that ended at their deadline, one after the other, up to the last
        let waited: Vec<&AgentEv> = checks
            .iter()
            .rev()
            .take_while(|a| a.json.get("why").and_then(Value::as_str) == Some("deadline"))
            .copied()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let waits: Vec<u64> = waited.iter().filter_map(|a| deadline_of(a)).collect();
        let probe_end = probe.map(|a| {
            let id = a.json.get("id").and_then(Value::as_u64).unwrap_or(0);
            let c = cmds.get(&id);
            let why: String = a
                .json
                .get("why")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .into();
            let tries = a.json.get("tries").and_then(Value::as_u64).unwrap_or(0);
            let (tries, deadline_s) = if why == "deadline" && waited.len() > 1 {
                (
                    waited
                        .iter()
                        .map(|w| w.json.get("tries").and_then(Value::as_u64).unwrap_or(0))
                        .sum(),
                    Some(waits.iter().sum()),
                )
            } else {
                (tries, deadline_of(a))
            };
            ProbeEnd {
                service: s.clone(),
                command: c.map(|c| c.text.clone()).unwrap_or_default(),
                why,
                tries,
                last_status: a.json.get("status").and_then(Value::as_u64),
                deadline_s,
            }
        });
        let restarted_after = restart_reason(&v).map(|why| match why {
            "after its power loss" => "while it was restarted after its power loss".to_string(),
            w => format!("while it was restarted ({w})"),
        });
        let what = if conv == Conv::Recovery {
            "while it started in the recovery boot after the power cut"
        } else if let Some(w) = &restarted_after {
            w.as_str()
        } else if core.contains("restart")
            || core.contains("after the faults")
            || core.contains("without faults")
        {
            "while it was restarted"
        } else {
            "while it started"
        };
        if let Some(p) = setup_fail {
            d.failure = "service-setup".into();
            d.summary = format!(
                "the setup command of {s} failed {what} ({})",
                exit_words(&p)
            );
            d.process = Some(p);
        } else if let Some(p) = svc_exit {
            d.failure = "service-exited".into();
            d.summary = format!(
                "{s} exited {what}, before its readiness check passed ({})",
                exit_words(&p)
            );
            d.process = Some(p);
            d.probe = probe_end;
        } else if let Some(pe) = probe_end {
            if pe.why == "deadline" {
                d.failure = "service-not-ready".into();
                d.summary = format!(
                    "{s} kept running but its readiness check `{}` did not pass in {} s ({} tries{})",
                    super::timeline::diff_cut(&pe.command, 80),
                    pe.deadline_s.unwrap_or(0),
                    pe.tries,
                    pe.last_status
                        .map(|x| format!(", last status {x}"))
                        .unwrap_or_default()
                ) + &waits_words(&waits);
                // hydo 0.13.1: a check that an import of hydo 0.13.0 or before wrote with
                // `chpst -u`, which fails when the check runs as the service's user
                if let Some(words) = hydo_build::oci_warn::ready_chpst(&pe.command, s) {
                    d.likely.push(format!(
                        "the check starts `{words}` inside hydo-oci {s}: an image built at the \
                         fingerprint epoch 8 or later runs the readiness check as the service's \
                         user already (guest.ready_as_user), and chpst run by a user that is not \
                         root stops at setgroups with status 1, so the check fails in every run; \
                         remove `{words}` from ready: (hydo compose of hydo 0.13.0 and before \
                         wrote it; `hydo build --check` warns of it)"
                    ));
                }
                d.likely.push(format!(
                    "either {s} is not answering where the check asks (another port or address, still \
                     loading), or the check itself fails: the evidence runs the check once and shows \
                     its output"
                ));
            } else {
                d.failure = "service-exited".into();
                d.summary = format!("{s}'s process ended {what} (its readiness check saw it die)");
            }
            d.probe = Some(pe);
        } else {
            d.failure = if core.contains("restart") {
                "restart"
            } else {
                "other"
            }
            .into();
            d.summary = format!("{core}: no exit or readiness result of {s} was recorded");
            if !evs
                .iter()
                .any(|a| matches!(a.kind, "exit" | "done" | "probe"))
            {
                d.summary.push_str(&format!(
                    " (the run's consoles carry no agent lines: on hvx they go over the host-call \
                     port; `hydo inspect diagnose {} --evidence` replays the run and reads them)",
                    rec.dir.display()
                ));
            }
        }
    } else if core.starts_with("ERROR provision failed") {
        d.failure = "provision".into();
        match exits
            .iter()
            .rev()
            .find(|p| p.at.as_ref().map(|x| x.conversation.as_str()) == Some("boot"))
        {
            Some(p) => {
                d.summary = format!("the provisioning command failed ({})", exit_words(p));
                d.process = Some(p.clone());
            }
            None => d.summary = "the provisioning command failed".into(),
        }
    } else if core.starts_with("ERROR mount data") {
        d.failure = "mount".into();
        d.summary = format!("the data disk could not be mounted: {core}");
    } else if core.starts_with("TIMEOUT") {
        d.failure = "timeout".into();
        d.summary = format!(
            "{core}: the phase ran out of its time limit (a command that never ends, a stuck \
             service, or a workload slower than workload.timeout)"
        );
    } else if core.starts_with("ERROR host time") {
        // Milestone 461 (tentative number): the hvx engine's verdict names the short turn that
        // made the run slow, and what to change
        d.failure = "timeout".into();
        d.summary = core.clone();
    } else if core.starts_with("ERROR agent lines full") {
        // Milestone 348: the hvx engine's verdict names the cause and what to change
        d.failure = "vm".into();
        d.summary = core.clone();
    } else if hydo_engine::is_host_error(&core) {
        // Milestone 420: the host had no memory for the run's VM: no verdict of the system
        d.failure = "host".into();
        d.summary = format!(
            "{core}: the host ran out of memory, so the run did not finish; this is not a result \
             of the system. Free memory on the host (fewer workers, fewer other VMs) and run the \
             schedule again"
        );
    } else if core.starts_with("ERROR vm") || core.starts_with("ERROR harness") {
        d.failure = "vm".into();
        d.summary = format!("{core}: the guest or the engine stopped (see engine.log)");
        // Milestone 451 (tentative number): the Mac engine could not load the image's root
        // (open items 242 and 244: the run ended without a word of guest.ram_mib)
        let log = std::fs::read(rec.dir.join("engine.log"))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if log.contains(ROOT_TOO_BIG) {
            d.summary = format!("{core}: {ROOT_TOO_BIG_WHY}");
            d.likely.insert(0, ROOT_TOO_BIG_WHY.into());
        } else if let Some(l) = log.lines().find(|l| l.contains(DISK_TOO_BIG)) {
            // ... and hvx's module could not map the image's disk
            d.summary = format!("{core}: {}", l.trim());
            d.likely.insert(0, l.trim().to_string());
        }
    } else if core.contains("ERROR control") || core.contains("diverged") {
        d.failure = "control".into();
        d.summary = core.clone();
    } else if kind == "violation" {
        d.failure = "violation".into();
        // Milestone 558 (tentative number): the lines the check printed before the one the
        // verdict quotes
        let core = format!("{core}{}", check_before(&exits, &rec.dir, &core));
        let has_agent = evs
            .iter()
            .any(|a| matches!(a.kind, "exit" | "done" | "probe"));
        if let Some(down) = service_down(rec, &evs, &exits, conv) {
            // a service that was down when the check ran (Milestone 192): a check that reads
            // it cannot tell its data from its absence, so "lost" may mean "not answering"
            d.service = Some(down.service.clone());
            let wh = conv_words(down.conv);
            match (down.process, down.probe) {
                (Some(p), probe) => {
                    d.failure = "service-exited".into();
                    d.summary = format!(
                        "a check failed: {core}. But {} exited {wh} before the verdict ({}), so \
                         the check may have read a service that was down rather than lost or \
                         wrong data; look at its log",
                        down.service,
                        exit_words(&p)
                    );
                    d.process = Some(p);
                    d.probe = probe;
                }
                (None, Some(pe)) => {
                    d.failure = "service-not-ready".into();
                    d.summary = format!(
                        "a check failed: {core}. But the readiness check of {} ended `{}` {wh} \
                         ({} tries{}), so the check may have read a service that was not \
                         answering rather than lost or wrong data; look at its log",
                        down.service,
                        pe.why,
                        pe.tries,
                        pe.last_status
                            .map(|x| format!(", last status {x}"))
                            .unwrap_or_default()
                    );
                    d.probe = Some(pe);
                }
                (None, None) => {}
            }
        } else if has_agent {
            d.summary = format!(
                "a check failed: {core}. No service exited and every readiness check passed; \
                 look at the state behind it with hydo inspect"
            );
        } else {
            d.summary = format!(
                "a check failed: {core}. The run's consoles carry no process ends (on hvx the \
                 agent's lines go over the host-call port), so whether a service was down is not \
                 known here: `hydo inspect diagnose {} --evidence` replays the run and reads \
                 them",
                rec.dir.display()
            );
        }
    } else {
        d.failure = "other".into();
        d.summary = core.clone();
    }
    // conclusions from every failed process (the main one first)
    if let Some(p) = &d.process {
        d.likely.extend(likely_of(p, &guest));
    }
    for p in &exits {
        if Some(p) != d.process.as_ref() {
            if let Some(l) = likely_of(p, &guest) {
                if !d.likely.contains(&l) {
                    d.likely.push(l);
                }
            }
        }
    }
    // Milestone 481 (tentative number): a program that aborted without a word and carries
    // AWS-LC's CPU jitter entropy source, from its file in the image's root tree
    add_jitter_entropy(rec, &mut d, &exits);
    d.exits = exits.into_iter().rev().take(10).collect();
    d.exits.reverse();
    let dir = rec.dir.display();
    // Milestone 406: what the run's resource account says. A full file system comes first: a
    // service that cannot write fails in ways its own message rarely names (CockroachDB's exit
    // status 6 and 10); then a service with far more threads than its peers.
    if let Some(r) = &rec.doc.resources {
        // the full file systems, and a `no space left on device` with room left
        let space = hydo_control::resources::warnings(r, &rec.doc.findings);
        let full = hydo_control::resources::full_filesystems(r).len();
        let all = hydo_control::resources::findings(r);
        for (i, l) in space.iter().enumerate() {
            d.likely.insert(i, l.clone());
        }
        d.likely.extend(all.into_iter().skip(full));
    }
    d.next = vec![
        format!("hydo inspect diagnose {dir} --evidence"),
        format!("hydo inspect start {dir} --at end"),
        format!("hydo inspect events {dir} --kind exit,probe,fault,verdict"),
    ];
    if let Some(s) = &d.service {
        d.next
            .insert(1, format!("hydo inspect logs {dir} {s} --lines 80"));
    }
    Some(d)
}

/// Milestone 481 (tentative number): name AWS-LC's jitter entropy as the cause of each aborted
/// process ([`super::entropy::cause`]) first among the likely causes, and in the summary for the
/// failed process itself. It reads the programs' files in the image's root tree beside the run's
/// image, and the services' logs that the run kept; without the tree it says nothing.
fn add_jitter_entropy(rec: &Recorded, d: &mut Diagnosis, exits: &[ProcessEnd]) {
    if !exits.iter().any(super::entropy::aborted) {
        return;
    }
    let Some(root) = super::drive::resolve(&rec.image_text, &rec.dir)
        .and_then(|i| hydo_contracts::stacks::root_of(&i))
    else {
        return;
    };
    let kept = kept_logs(&rec.dir);
    let main = d.process.clone();
    let mut found = Vec::new();
    for p in main.iter().chain(exits.iter().rev()) {
        let log = kept_log_of(&kept, &p.handle, false);
        if let Some(why) = super::entropy::cause(&root, p, log) {
            if !found.contains(&why) {
                if main.as_ref() == Some(p) {
                    d.summary.push_str(&format!("; {why}"));
                }
                found.push(why);
            }
        }
    }
    // Milestone 489 (tentative number): a run whose failure names no process (a check failed
    // after a workload command's program aborted) gets the cause in its summary too
    if main.is_none() {
        if let Some(why) = found.first() {
            let look = "; look at the state behind it with hydo inspect";
            if let Some(head) = d.summary.strip_suffix(look) {
                d.summary = format!("{head}, but {why}");
            } else {
                d.summary.push_str(&format!("; {why}"));
            }
        }
    }
    for why in found.into_iter().rev() {
        d.likely.retain(|l| !l.contains("aborted itself (SIGABRT"));
        d.likely.insert(0, why);
    }
}

/// A service that was down in the verdict's conversation: its process ended (by itself, not by
/// a signal hydo sent) and was not started again, or its last readiness check did not pass.
struct Down {
    service: String,
    conv: Conv,
    process: Option<ProcessEnd>,
    probe: Option<ProbeEnd>,
}

/// The commands a conversation's agent events can name: its own, and for the workload the boot's
/// too (the services the boot started run on from snapshot S1 with the boot's command numbers).
fn sends_seen(
    rec: &Recorded,
    conv: Conv,
) -> std::collections::BTreeMap<u64, super::timeline::Sent> {
    let mut m = sends(rec, conv);
    if conv == Conv::Run {
        for (id, c) in sends(rec, Conv::Boot) {
            m.entry(id).or_insert(c);
        }
    }
    m
}

/// The services of the run: the handles of commands started with `HYDO_SVC=<handle>` and the
/// processes readiness checks watch.
fn service_names(rec: &Recorded) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for c in Conv::ALL {
        for s in sends(rec, c).values() {
            let name = if s.op == "spawn" {
                s.h.clone().filter(|h| {
                    s.json
                        .get("env")
                        .and_then(Value::as_array)
                        .is_some_and(|e| {
                            e.iter()
                                .any(|x| x.as_str() == Some(&format!("HYDO_SVC={h}")))
                        })
                })
            } else if s.op == "probe" {
                s.json
                    .get("alive")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            } else {
                None
            };
            if let Some(n) = name {
                if !v.contains(&n) {
                    v.push(n);
                }
            }
        }
    }
    v
}

/// The first service that was down in conversation `conv` when the verdict was given.
fn service_down(rec: &Recorded, evs: &[AgentEv], exits: &[ProcessEnd], conv: Conv) -> Option<Down> {
    let services = service_names(rec);
    let cmds = sends_seen(rec, conv);
    let probe_of = |a: &AgentEv| -> Option<ProbeEnd> {
        let id = a.json.get("id").and_then(Value::as_u64)?;
        let c = cmds.get(&id)?;
        let s = c.json.get("alive").and_then(Value::as_str)?;
        Some(ProbeEnd {
            service: s.to_string(),
            command: c.text.clone(),
            why: a
                .json
                .get("why")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .into(),
            tries: a.json.get("tries").and_then(Value::as_u64).unwrap_or(0),
            last_status: a.json.get("status").and_then(Value::as_u64),
            deadline_s: c
                .json
                .get("deadline_ms")
                .and_then(Value::as_u64)
                .map(|ms| ms / 1000),
        })
    };
    // the last readiness result of each service in the conversation
    let last_probe = |s: &str| {
        evs.iter()
            .rev()
            .filter(|a| a.conv == conv && a.kind == "probe")
            .filter_map(probe_of)
            .find(|p| p.service == s)
    };
    for s in &services {
        let last_spawn = cmds
            .iter()
            .rev()
            .find(|(_, c)| c.op == "spawn" && c.h.as_deref() == Some(s))
            .map(|(id, _)| *id);
        let exit = evs.iter().rev().find(|a| {
            a.conv == conv
                && a.kind == "exit"
                && a.json.get("h").and_then(Value::as_str) == Some(s)
                && a.json.get("id").and_then(Value::as_u64) == last_spawn
        });
        if let (Some(a), Some(spawn)) = (exit, last_spawn) {
            let signalled = cmds
                .range(spawn + 1..)
                .any(|(_, c)| c.op == "signal" && c.h.as_deref() == Some(s));
            let p = exits.iter().find(|p| {
                p.handle == *s
                    && p.at.as_ref().map(|x| x.conversation.as_str()) == Some(conv.name())
                    && p.at.as_ref().map(|x| x.stop) == a.stop
            });
            if let (false, Some(p)) = (signalled, p) {
                if p.signal_by_hydo != Some(true) {
                    return Some(Down {
                        service: s.clone(),
                        conv,
                        process: Some(p.clone()),
                        probe: last_probe(s).filter(|pe| pe.why != "ok"),
                    });
                }
            }
        }
        if let Some(pe) = last_probe(s).filter(|pe| pe.why != "ok") {
            return Some(Down {
                service: s.clone(),
                conv,
                process: None,
                probe: Some(pe),
            });
        }
    }
    None
}

fn conv_words(c: Conv) -> &'static str {
    match c {
        Conv::Boot => "while the image booted",
        Conv::Run => "during the workload",
        Conv::Recovery => "in the recovery boot after the power cut",
    }
}

fn exit_words(p: &ProcessEnd) -> String {
    match (&p.signal_name, p.timed_out) {
        (Some(n), _) => format!("killed by SIG{n}, status {}", p.status),
        (None, Some(true)) => format!("timed out, status {}", p.status),
        _ => format!("exit status {}", p.status),
    }
}

// ---------------------------------------------------------------- the evidence

/// Runs a list of works one after another at the stop, then ends the conversation.
struct Batch {
    works: Vec<(String, String, Work)>,
    i: usize,
    stops: u64,
}

impl Taker for Batch {
    fn step(&mut self, _stop: &StopInfo, seen: &[Seen], out: &mut Out) {
        let mut seen = seen;
        while self.i < self.works.len() {
            let w = &mut self.works[self.i].2;
            w.step(seen, out);
            seen = &[];
            if w.stops > 50_000 && !w.finished() {
                w.failed = Some("no answer".into());
            }
            if !w.finished() {
                return;
            }
            self.stops += w.stops;
            self.i += 1;
        }
        out.end(Ending::Verdict("HYDO-ORACLE: OK inspect".into()));
    }
}

const TAIL: u64 = 3000;
/// How many last lines of each file of a service's `logs:` the evidence reads.
const LOG_FILE_LINES: u64 = 30;
/// How much of the end of each service's log the evidence reads and writes into the run
/// directory as `logs/<service>.log` (Milestone 239); `result.json` keeps the last [`TAIL`] bytes.
const LOG_KEEP: u64 = 64 * 1024;
/// The run directory's folder of service logs.
pub const LOGS_DIR: &str = "logs";
/// At most this many last lines of the failing service's log go into the summary, whole.
const QUOTE_LINES: usize = 5;
/// The summary quotes whole lines from the end while they fit into this many characters (at
/// least one line, however long).
const QUOTE_CHARS: usize = 600;

/// The replayed agent events of a run (conversation, stop, the agent's line).
pub type Replayed = Vec<(Conv, StopInfo, Value)>;

/// The evidence, and when the run's consoles carry no agent lines (hvx's host-call port), the
/// diagnosis made again from the agent events the replay saw. The replayed events are returned.
pub fn with_evidence(ctx: &Ctx, rec: &Recorded, d: Diagnosis) -> (Diagnosis, Replayed) {
    let mut d = d;
    let ev = evidence(ctx, rec, &mut d);
    let console = agent_events(rec);
    let has_agent = console
        .iter()
        .any(|a| matches!(a.kind, "exit" | "done" | "probe" | "refused"));
    if has_agent || ev.is_empty() {
        return (d, ev);
    }
    let mut evs = console;
    evs.extend(
        ev.iter()
            .filter_map(|(c, s, v)| super::timeline::replayed(rec, *c, s.n, s.at, v.clone())),
    );
    let Some(mut d2) = host_from(rec, evs) else {
        return (d, ev);
    };
    for k in d.kernel.drain(..) {
        if !d2.kernel.contains(&k) {
            d2.kernel.push(k);
        }
    }
    d2.evidence_status = d.evidence_status;
    d2.evidence_note = d.evidence_note;
    d2.evidence = d.evidence;
    refine_at(&mut d2, &rec.dir);
    (d2, ev)
}

/// Read in the guest at the verdict's stop, by one replay. Fills `d.evidence` and `d.kernel`;
/// returns the agent events the replay saw.
pub fn evidence(ctx: &Ctx, rec: &Recorded, d: &mut Diagnosis) -> Replayed {
    let Some(target) = rec.end() else {
        d.evidence_status = "not-collected".into();
        d.evidence_note = Some("the run has no recorded end".into());
        return Vec::new();
    };
    let tmp = super::session::scratch(ctx, "diagnose");
    let r = (|| -> Result<(Batch, Replayed), Problem> {
        let m = super::session::machine(ctx, rec, &tmp)?;
        let refused = refused_after_cut(rec, d, &kept_logs(&rec.dir));
        let mut works = plan_works(&m.plan, d, &failed_commands(rec, target), &refused);
        let mut b = Batch {
            works: std::mem::take(&mut works),
            i: 0,
            stops: 0,
        };
        let (_, reach) = m.reach(rec, target, &mut b, false, &tmp.join("engine.err"))?;
        Ok((b, reach.events))
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    match r {
        Err(p) => {
            d.evidence_status = "failed".into();
            d.evidence_note = Some(p.message);
            Vec::new()
        }
        Ok((b, events)) => {
            d.evidence_status = "collected".into();
            d.evidence_note = Some(format!(
                "read in the guest at {} by a replay of the run (the recorded run is unchanged)",
                target.point()
            ));
            for (what, source, w) in b.works {
                if let Some(mut e) = to_evidence(&what, &source, &w) {
                    if let Some(svc) = what.strip_prefix("the log of ") {
                        keep_log(&rec.dir, svc, &mut e);
                    }
                    // Milestone 509 (tentative number): the output of a failed `setup:`
                    // command (a migration's traceback), beside the service's log
                    if let Some(svc) = what.strip_prefix(SETUP_LOG) {
                        keep_log(&rec.dir, &format!("{svc}.setup"), &mut e);
                    }
                    if let Some(svc) = what.strip_prefix(EARLIER_LOG) {
                        keep_log(&rec.dir, &format!("{svc}.before-restart"), &mut e);
                    }
                    // Milestone 348: a workload command's output, beside the services' logs
                    if let Some(id) = what.strip_prefix(COMMAND_OUTPUT) {
                        keep_log(&rec.dir, &format!("command.{id}"), &mut e);
                    }
                    if what == WORKLOAD_OUTPUT {
                        keep_log(&rec.dir, "workload", &mut e);
                    }
                    if what == "the kernel's messages" {
                        for l in e.text.lines().filter(|l| kernel_worth(l)) {
                            if !d.kernel.iter().any(|k| k == l) {
                                d.kernel.push(l.to_string());
                            }
                        }
                    }
                    d.evidence.push(e);
                }
            }
            refine_at(d, &rec.dir);
            events
        }
    }
}

/// The evidence of the output of a service's `setup:` commands, before the service's name; kept
/// as `logs/<service>.setup.log`.
const SETUP_LOG: &str = "the setup log of ";

/// The evidence of a service's log before its last restart (`<log>.old`, Milestone 367), before
/// the service's name; kept as `logs/<service>.before-restart.log`.
const EARLIER_LOG: &str = "the log before the last restart of ";

/// How many failed composed commands the evidence reads the output of (Milestone 348).
const COMMANDS_MAX: usize = 4;
/// The evidence of a failed composed command's output, before the command's id.
const COMMAND_OUTPUT: &str = "the output of the command ";
/// The evidence of a plain workload's output (`workload.run`, Milestone 348).
const WORKLOAD_OUTPUT: &str = "the workload's output";

/// The composed workload's commands that ended with an exit status other than 0 in the
/// conversation of `target`, from the controller's `HYDO-CMD end i=<entry> cmd=<id> rc=<rc>`
/// reports: (the command's id, its output's file name in the composer's folder), the first
/// failure of each id, at most [`COMMANDS_MAX`] (Milestone 348). The output stays in the guest,
/// so only the replay can read it.
fn failed_commands(rec: &Recorded, target: Target) -> Vec<(String, String)> {
    let Some(t) = rec.transcript(target.conv) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for r in &t.records {
        let hydo_control::Record::Report { line, .. } = r else {
            continue;
        };
        if let Some(c) = failed_command(line) {
            if out.len() < COMMANDS_MAX && !out.iter().any(|(id, _)| *id == c.0) {
                out.push(c);
            }
        }
    }
    out
}

/// (id, `log.<entry>`) of a `HYDO-CMD end` report whose exit status is not 0.
fn failed_command(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("HYDO-CMD end ")?;
    let word = |k: &str| {
        rest.split(' ')
            .find_map(|w| w.strip_prefix(k))
            .map(str::to_string)
    };
    let (entry, id, rc) = (word("i=")?, word("cmd=")?, word("rc=")?);
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    };
    (rc != "0" && plain(&entry) && plain(&id)).then(|| (id, format!("log.{entry}")))
}

/// The reads of the evidence: the failing service's log first, then every other service's, the
/// provisioning's and setup logs, the output of the workload's failed commands (`cmds`, from
/// [`failed_commands`]) or of a plain workload, the readiness check run once, the kernel's
/// messages, memory and processes.
fn plan_works(
    plan: &Plan,
    d: &Diagnosis,
    cmds: &[(String, String)],
    refused: &[String],
) -> Vec<(String, String, Work)> {
    let l = &plan.layout;
    let mut v: Vec<(String, String, Work)> = Vec::new();
    let tail_of = |p: String, n: u64| {
        Work::read(vec![FileReq {
            path: p,
            offset: n,
            max: n,
            tail: true,
        }])
    };
    let tail = |p: String| tail_of(p, TAIL);
    let mut names: Vec<String> = plan.services.iter().map(|s| s.name.clone()).collect();
    if let Some(s) = &d.service {
        names.retain(|n| n != s);
        names.insert(0, s.clone());
    }
    let bb = l.busybox.as_str();
    let ex = |script: String, ns: Option<String>| {
        Work::exec(bb, script, env(plan), ns, super::TIMEOUT_MS, TAIL)
    };
    for s in &names {
        let p = l.log_of(s);
        // Milestone 367: its log before its last restart, which a kill or a restart keeps
        let old = format!("{p}.old");
        v.push((format!("the log of {s}"), p.clone(), tail_of(p, LOG_KEEP)));
        v.push((
            format!("{EARLIER_LOG}{s}"),
            old.clone(),
            tail_of(old, LOG_KEEP),
        ));
        // the service's own log files (`logs:`, `errors.files`): databases write theirs into
        // their data directories, not to their output (Milestone 202)
        if let Some(sv) = plan.service(s).filter(|sv| !sv.logs.is_empty()) {
            v.push((
                format!("the log files of {s}"),
                sv.logs.join(" "),
                Work::exec(
                    bb,
                    super::log_files_script(&sv.logs, LOG_FILE_LINES),
                    env(plan),
                    None,
                    super::TIMEOUT_MS,
                    4 * TAIL,
                ),
            ));
        }
    }
    if let Some(s) = &d.service {
        let p = format!("{}/{s}.setup.log", l.dir);
        v.push((format!("{SETUP_LOG}{s}"), p.clone(), tail(p)));
    }
    // Milestone 348: the workload's own output stays in the guest (open items 157 and 170)
    if plan.compose.is_some() {
        for (id, file) in cmds {
            let p = format!("{}/compose/{file}", l.dir);
            v.push((
                format!("{COMMAND_OUTPUT}{id}"),
                p.clone(),
                tail_of(p, LOG_KEEP),
            ));
        }
    } else {
        let p = format!("{}/workload.log", l.dir);
        v.push((WORKLOAD_OUTPUT.into(), p.clone(), tail_of(p, LOG_KEEP)));
    }
    if d.failure == "provision" {
        let p = format!("{}/provision.log", l.dir);
        v.push(("the provisioning's log".into(), p.clone(), tail(p)));
    }
    if let (Some(s), "service-not-ready" | "other") = (&d.service, d.failure.as_str()) {
        if let Some(sv) = plan.service(s) {
            let ns = netns_of(plan, Some(s)).ok().flatten();
            v.push((
                format!("the readiness check of {s}, run once"),
                sv.ready.clone(),
                ex(format!(". {} 2>/dev/null; {}", l.prelude, sv.ready), ns),
            ));
        }
    }
    // Milestone 555 (tentative number): the end of each file that the failing service refused
    // after a power cut ([`refused_after_cut`]): its size and the zero bytes at its end
    if let (Some(s), false) = (&d.service, refused.is_empty()) {
        let script = zero_tail_script(refused);
        v.push((
            format!("{REFUSED_END}{s}"),
            refused.join(" "),
            ex(script, None),
        ));
    }
    let dmesg = "dmesg | grep -E 'Out of memory|oom-kill|Killed process|segfault|general protection|Kernel panic|BUG:|Oops|blocked for more than|page allocation failure' | tail -n 20; echo '--- the last lines'; dmesg | tail -n 15";
    v.push((
        "the kernel's messages".into(),
        dmesg.into(),
        ex(dmesg.into(), None),
    ));
    v.push((
        "memory".into(),
        "free -m".into(),
        ex("free -m".into(), None),
    ));
    v.push((
        "processes".into(),
        "ps -o pid,ppid,stat,rss,args".into(),
        ex(
            "ps -o pid,ppid,stat,rss,args 2>/dev/null || ps".into(),
            None,
        ),
    ));
    v
}

fn to_evidence(what: &str, source: &str, w: &Work) -> Option<Evidence> {
    let g = w.got.first()?;
    if let Some(e) = &g.error {
        if w.ended.is_none() {
            // a file that is not there is no evidence (a service without a setup log)
            let _ = e;
            return None;
        }
    }
    let mut text = g.text();
    if let (Some(err), Some(_)) = (w.got.get(1), &w.ended) {
        let t = err.text();
        if !t.trim().is_empty() {
            text.push_str("\n--- stderr\n");
            text.push_str(&t);
        }
    }
    Some(Evidence {
        what: what.into(),
        source: source.into(),
        text,
        bytes: g.size,
        truncated: g.truncated(),
        status: w.ended.as_ref().map(|e| e.status as u64),
    })
}

/// One service's memory at the end of a run (`hydo run --memory`, Milestone 239).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryPeak {
    pub service: String,
    /// The sum of the peak resident sizes (VmHWM) of the service's processes, in KiB.
    pub peak_kib: u64,
    /// The sum of their resident sizes now (VmRSS), in KiB.
    pub now_kib: u64,
    pub processes: usize,
}

/// The guest's lines `<VmHWM kB> <VmRSS kB> <fd 1's target>` per process, read by
/// [`memory_peaks`]: a service's processes write to its log, so their standard output names it.
fn memory_script(bb: &str) -> String {
    format!(
        "for p in /proc/[0-9]*; do o=$({bb} readlink $p/fd/1 2>/dev/null) || continue; \
         h=$({bb} sed -n 's/^VmHWM:[^0-9]*\\([0-9]*\\).*/\\1/p' $p/status 2>/dev/null); \
         r=$({bb} sed -n 's/^VmRSS:[^0-9]*\\([0-9]*\\).*/\\1/p' $p/status 2>/dev/null); \
         echo \"${{h:-0}} ${{r:-0}} $o\"; done; \
         {bb} awk '/^MemTotal:/ {{t=$2}} /^MemAvailable:/ {{a=$2}} END {{print \"meminfo\", t, a}}' \
         /proc/meminfo"
    )
}

/// The guest's `MemTotal` and `MemAvailable` in KiB, from the line `meminfo <total> <available>`
/// of [`memory_script`] (Milestone 485).
fn meminfo_of(out: &str) -> Option<(u64, u64)> {
    out.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next()? == "meminfo").then_some(())?;
        Some((w.next()?.parse().ok()?, w.next()?.parse().ok()?))
    })
}

/// What [`memory_peaks`] read in the guest at the end of a run.
pub struct GuestMemory {
    pub peaks: Vec<MemoryPeak>,
    /// `MemTotal` and `MemAvailable` in KiB (Milestone 485), None when not read.
    pub meminfo: Option<(u64, u64)>,
}

/// The lines of [`memory_script`] summed per service, for (service, its log) in the plan's
/// order; a process whose output goes elsewhere (the workload, the agent) is left out.
fn memory_of(services: &[(String, String)], out: &str) -> Vec<MemoryPeak> {
    let mut v: Vec<MemoryPeak> = services
        .iter()
        .map(|(s, _)| MemoryPeak {
            service: s.clone(),
            peak_kib: 0,
            now_kib: 0,
            processes: 0,
        })
        .collect();
    for l in out.lines() {
        let mut w = l.splitn(3, ' ');
        let (Some(h), Some(r), Some(o)) = (w.next(), w.next(), w.next()) else {
            continue;
        };
        let Some(i) = services.iter().position(|(_, log)| log == o.trim()) else {
            continue;
        };
        let m = &mut v[i];
        m.peak_kib += h.parse::<u64>().unwrap_or(0);
        m.now_kib += r.parse::<u64>().unwrap_or(0);
        m.processes += 1;
    }
    v
}

/// Each service's memory at the end of the recorded run in `dir`, read in the guest by one
/// replay to the run's end (the recorded run is unchanged, so no fingerprint moves). Only the
/// processes alive at the end count: a process that was killed or restarted took its peak with
/// it.
pub fn memory_peaks(ctx: &Ctx, dir: &Path) -> Result<GuestMemory, String> {
    let rec = Recorded::load(dir).map_err(|p| p.message)?;
    let target = rec.end().ok_or("the run has no recorded end")?;
    let tmp = super::session::scratch(ctx, "memory");
    let r = (|| -> Result<(Plan, Batch), Problem> {
        let m = super::session::machine(ctx, &rec, &tmp)?;
        let bb = m.plan.layout.busybox.clone();
        let w = Work::exec(
            &bb,
            memory_script(&bb),
            env(&m.plan),
            None,
            super::TIMEOUT_MS,
            64 * 1024,
        );
        let mut b = Batch {
            works: vec![("memory".into(), String::new(), w)],
            i: 0,
            stops: 0,
        };
        m.reach(&rec, target, &mut b, false, &tmp.join("engine.err"))?;
        Ok((m.plan.clone(), b))
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    let (plan, b) = r.map_err(|p| p.message)?;
    let w = &b.works[0].2;
    if let Some(f) = &w.failed {
        return Err(f.clone());
    }
    let out = w.got.first().map(|g| g.text()).unwrap_or_default();
    let services: Vec<(String, String)> = plan
        .services
        .iter()
        .map(|s| (s.name.clone(), plan.layout.log_of(&s.name)))
        .collect();
    Ok(GuestMemory {
        peaks: memory_of(&services, &out),
        meminfo: meminfo_of(&out),
    })
}

/// A service log's text without terminal colour and cursor codes.
pub fn strip_ansi(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match it.next() {
            // CSI: parameters and intermediates up to a final byte @..~
            Some('[') => {
                for x in it.by_ref() {
                    if ('@'..='~').contains(&x) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ESC \
            Some(']') => {
                while let Some(x) = it.next() {
                    if x == '\u{7}' {
                        break;
                    }
                    if x == '\u{1b}' {
                        it.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The log as read (its last [`LOG_KEEP`] bytes, colour codes removed) into
/// `<run dir>/logs/<service>.log`, and the evidence cut to its last [`TAIL`] bytes at a line
/// start, so that `result.json` keeps its size and every quoted line is whole.
fn keep_log(dir: &Path, svc: &str, e: &mut Evidence) {
    let clean = strip_ansi(&e.text);
    let clean = if e.truncated {
        // the first line of a tail read starts in the middle
        match clean.split_once('\n') {
            Some((_, rest)) if !rest.is_empty() => rest.to_string(),
            _ => clean,
        }
    } else {
        clean
    };
    let logs = dir.join(LOGS_DIR);
    if std::fs::create_dir_all(&logs).is_ok() {
        let _ = std::fs::write(logs.join(format!("{svc}.log")), &clean);
    }
    let (text, cut) = evidence_tail(&clean);
    e.truncated |= cut;
    e.text = text;
}

/// The last [`TAIL`] bytes of a log for `result.json`, from a line's start, and whether it was
/// cut.
fn evidence_tail(clean: &str) -> (String, bool) {
    let keep = TAIL as usize;
    if clean.len() <= keep {
        return (clean.to_string(), false);
    }
    let mut at = clean.len() - keep;
    while !clean.is_char_boundary(at) {
        at += 1;
    }
    let t = &clean[at..];
    let text = match t.split_once('\n') {
        Some((_, rest)) if !rest.is_empty() => rest.to_string(),
        _ => t.to_string(),
    };
    (text, true)
}

/// The last lines of a log for the summary: whole lines, the last [`QUOTE_LINES`] at most,
/// while they fit into [`QUOTE_CHARS`] characters, and at least the last one.
fn last_lines(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut out: Vec<String> = Vec::new();
    let mut used = 0usize;
    for l in lines.iter().rev().take(QUOTE_LINES) {
        let n = l.chars().count();
        if !out.is_empty() && used + n > QUOTE_CHARS {
            break;
        }
        used += n;
        out.push(l.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    out.reverse();
    out
}

/// Words of a service's last log lines that name a cause in its environment: a permission it
/// lacks, a read-only file system, a program or library that cannot run, memory or an address it
/// cannot get.
const ENVIRONMENT_WORDS: &[&str] = &[
    "permission denied",
    "operation not permitted",
    "read-only file system",
    "exec format error",
    "error while loading shared libraries",
    "cannot allocate memory",
    "out of memory",
    "address already in use",
];

/// Words of a service's last log lines that name damaged or lost data, from the file system
/// (`EUCLEAN`, `EIO`, `EBADMSG`) or from the service's own checks.
const DATA_WORDS: &[&str] = &[
    "structure needs cleaning",
    "input/output error",
    "bad message",
    "corrupt",
    "checksum",
    "invalid page",
    "invalid record",
    "invalid magic",
    "bad magic",
    "unexpected end",
    "truncated",
    "no such file or directory",
];

/// Milestone 316: the rule for a service that did not start in the recovery boot after a power
/// cut, whose verdict is always `VIOLATION service cannot recover (committed data
/// unrecoverable)`. When its last log lines name a cause in its environment
/// ([`ENVIRONMENT_WORDS`]) and none of them names damaged or missing data ([`DATA_WORDS`]; a
/// missing file counts as data, since a lying disk loses files), the diagnosis says so and does
/// not repeat the claim of lost data: the line with the cause. The verdict and the explorer's
/// class stay, so every recorded value stays. A user's PostgreSQL that found devtmpfs's
/// `/dev/shm` in its recovery boot stopped with `could not open shared memory segment ...:
/// Permission denied`, and the run claimed its committed data unrecoverable.
fn environment_cause(tail: &[String]) -> Option<String> {
    let has = |l: &str, words: &[&str]| {
        let l = l.to_lowercase();
        words.iter().any(|w| l.contains(w))
    };
    if tail.iter().any(|l| has(l, DATA_WORDS)) {
        return None;
    }
    tail.iter()
        .rev()
        .find(|l| has(l, ENVIRONMENT_WORDS))
        .map(|l| l.chars().take(200).collect())
}

/// The evidence of the end of the files that a service refused after a power cut, before the
/// service's name (Milestone 555, tentative number).
const REFUSED_END: &str = "the end of the files refused by ";

/// The fewest zero bytes at a file's end that [`zero_tail_cause`] counts: a text record never
/// ends in a NUL, and the zero tails of Milestone 554 had 64 to 4,052 bytes.
const ZERO_TAIL_MIN: u64 = 8;

/// Milestone 555 (tentative number): the names of the files that a service's last log lines
/// `log` say it could not load: the words that look like a file's name (a dot or a slash, a
/// letter, only the characters of a plain name) in the lines that name damaged data
/// ([`DATA_WORDS`], without a missing file). Redis 7.4 ends with `Bad file format reading the
/// append only file appendonly.aof.1.incr.aof: make a backup of your AOF file, then use
/// ./redis-check-aof --fix <filename.manifest>`. At most three names.
fn refused_files(log: &str) -> Vec<String> {
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(30)..];
    let mut out: Vec<String> = Vec::new();
    for l in tail {
        let low = l.to_lowercase();
        let damaged = DATA_WORDS
            .iter()
            .filter(|w| **w != "no such file or directory")
            .any(|w| low.contains(w))
            || low.contains("bad file format");
        if !damaged {
            continue;
        }
        for w in l.split(|c: char| c.is_whitespace() || "\"'`(),;=".contains(c)) {
            // a placeholder of the program's advice (`<filename.manifest>`) is no file
            if w.contains(['<', '>']) {
                continue;
            }
            let w = w.trim_end_matches([':', '.']);
            let name = w.rsplit('/').next().unwrap_or(w);
            let plain = name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
            let filelike = (w.contains('.') || w.contains('/'))
                && name.contains('.')
                && name.chars().any(|c| c.is_ascii_alphabetic())
                && !w.contains("://")
                && !name.starts_with('.')
                && (3..=120).contains(&name.len());
            if plain && filelike && !out.iter().any(|o| o == name) && out.len() < 3 {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The files of `refused` that a service refused in the recovery boot after a power cut, from
/// its log that the run kept; empty for any other failure.
fn refused_after_cut(rec: &Recorded, d: &Diagnosis, kept: &[(String, String)]) -> Vec<String> {
    let recovery = rec.end().map(|t| t.conv) == Some(Conv::Recovery);
    match (&d.service, recovery) {
        (Some(s), true) => kept_log_of(kept, s, true)
            .map(refused_files)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The guest's script that finds each file of `names` on the data disk (at most three each) and
/// prints `<size> <zero bytes at its end> <path>`, the zeros counted in its last 4 KiB.
fn zero_tail_script(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
    format!(
        "for n in {}; do find /data -xdev -type f -name \"$n\" 2>/dev/null | head -n 3; done | \
         while read -r f; do s=$(wc -c < \"$f\"); z=$(tail -c 4096 \"$f\" | od -An -v -tx1 | \
         awk '{{for(i=1;i<=NF;i++){{if($i==\"00\")z++;else z=0}}}} END{{print z+0}}'); \
         echo \"$s $z $f\"; done",
        quoted.join(" ")
    )
}

/// Milestone 555 (tentative number): the conclusion when a file that service `s` refused after
/// a power cut ends in zero bytes, from the output `out` of [`zero_tail_script`]; `log` is the
/// service's log (for Redis's words). An exploration of a project with Redis's append-only file
/// beside a database on the same disk ended almost every cut with `service cannot recover
/// (redis)`, because ext4's `data=ordered` can store an appended file's new size before its last
/// bytes (Milestone 554, redis/redis#5177). The verdict and the explorer's class stay: real
/// hardware does the same.
fn zero_tail_cause(s: &str, out: &str, log: &str) -> Option<(String, String)> {
    let (size, zeros, path) = out.lines().find_map(|l| {
        let mut w = l.splitn(3, ' ');
        let size: u64 = w.next()?.trim().parse().ok()?;
        let zeros: u64 = w.next()?.trim().parse().ok()?;
        let path = w.next()?.trim().to_string();
        (zeros >= ZERO_TAIL_MIN && zeros <= size).then_some((size, zeros, path))
    })?;
    let count = if zeros >= 4096 {
        "at least 4,096".to_string()
    } else {
        zeros.to_string()
    };
    let redis = if log.to_lowercase().contains("append only file") {
        "; Redis's aof-load-truncated accepts only a file that ends early, not one that ends in \
         zeros, and redis-check-aof --fix repairs it by hand"
    } else {
        ""
    };
    let likely = format!(
        "{s} refused {path} in the recovery boot after the power cut, and the file ends in {count} \
         zero bytes ({size} bytes in all). Real hardware leaves the same zeros: in ext4's default \
         mode, data=ordered, a journal commit can store an appended file's new size before its \
         last bytes reach the disk, most often when another program on the same disk syncs \
         (redis/redis#5177; `hydo guide faults`). The verdict stands, because {s} does not start \
         after such a power cut on a real machine either. To test past it and see what else the \
         cuts do, set data.mount: \"rw,data=journal\" in hydo/hydo.yaml (ext4 then journals the \
         data with the size), or give {s} a setting that loads a file with a damaged end, where \
         it has one{redis}"
    );
    let summary = format!(
        "{path} ends in {count} zero bytes, which ext4 leaves after a power cut on real hardware \
         too (the first likely cause)"
    );
    Some((summary, likely))
}

/// Milestone 428: words of a service's log that name a known limit of the guest (`hydo guide
/// hazards`): every word of an entry in the log, and what the entry says. A program that stops
/// at its start for one of them gives the same verdict as any other start that fails, so the
/// diagnosis names the cause.
const KNOWN_HAZARDS: &[(&[&str], &str)] = &[
    (
        &["CPU Jitter entropy RNG initialization failed"],
        "its crypto library runs in FIPS mode (AWS-LC, as Rust's aws-lc-rs with its fips \
         feature builds it), whose CPU jitter entropy source cannot start in the guest: each \
         read of the clock moves the guest's clock by the same step, so the source's health \
         test finds no jitter (`hydo guide hazards`, \"Programs that gather entropy from the \
         clock\"); set guest.clock_jitter: true, run a build without FIPS mode, or run the \
         program the entrypoint starts",
    ),
    (
        &["fips140/drbg: failed to obtain initial entropy"],
        "Go's FIPS mode (GODEBUG=fips140=on) cannot gather its first entropy in the guest \
         (`hydo guide hazards`, \"Programs that gather entropy from the clock\"); set \
         guest.clock_jitter: true, or turn the mode off",
    ),
    (
        &["restricted-workspace"],
        "Rocket.Chat 7 and later refuse every message of a workspace without a license that \
         cannot reach the vendor's cloud (`restricted-workspace`), and the guest has no \
         network; give the service a license, or put a changed copy of the file that decides \
         it into the root with root.files and mount it over the image's file with mounts:, as \
         the example hydo/onboard/examples/rocketchat does (`hydo guide hazards`, \"Programs \
         that need their vendor\")",
    ),
    (
        &["getppid()", "Operation not permitted"],
        "the program sends its parent a signal (gunicorn's when_ready sends SIGUSR1), and its \
         parent is hydo's agent, which a program that runs as another user may not signal; \
         give the image service `own_parent: true` (MANIFEST.md, \"The parent of an image \
         service's program\"), the default for images built at the fingerprint epoch 8",
    ),
    (
        &["can only run as pid 1"],
        "the image starts s6-overlay's /init, which stops unless it is process 1, as a \
         container's program is; give the image service `pid_namespace: true` (MANIFEST.md, \
         \"Process 1 of its own PID namespace\"), which `hydo compose` sets for such an image",
    ),
    // Milestone 449: Nextcloud's first start copied about 700 MiB into the image's root, which
    // lives in guest RAM on the Mac, and stopped; the readiness check passed on nginx's answer
    (&["No space left on device"], FULL_DISK),
    (&["ENOSPC"], FULL_DISK),
    // Milestone 556 (tentative number): .NET's words (KurrentDB's chunk files of 256 MiB, which
    // it allocates whole: `Failed to create ... with allocation size '268439552' because the
    // disk was full`), and those of other programs that check the room first
    (&["because the disk was full"], FULL_DISK),
    (&["not enough space on the disk"], FULL_DISK),
    (&["disk is full"], FULL_DISK),
];

/// What the Mac engine prints when the kernel and the image's compressed root do not fit in
/// guest RAM at all (`hydo_hvm`'s boot), before the guest starts.
pub const ROOT_TOO_BIG: &str = "the kernel or the initramfs does not fit in guest RAM";

/// What the hvx engine prints when the module cannot map the image's disk (Milestone 451,
/// tentative number: a disk above 4 GiB on a module without sparse disks).
pub const DISK_TOO_BIG: &str = "HVX_SET_DISK: the image's disk is";

/// What the diagnosis and `hydo onboard --auto` say of [`ROOT_TOO_BIG`] (Milestone 451,
/// tentative number).
pub const ROOT_TOO_BIG_WHY: &str = "the Mac engine could not load the image: the kernel and the \
    compressed root do not fit in guest RAM (the engine says `the kernel or the initramfs does not \
    fit in guest RAM`). Raise guest.ram_mib (`hydo build --check` says how much the root needs), \
    or put the root on the image's disk with guest.root: disk (MANIFEST.md, \"The root on the \
    disk\")";

/// Milestone 449: what a service's output that says `No space left on device` (ENOSPC) means.
const FULL_DISK: &str = "a file system that it writes is full (`No space left on device`): an \
     image service writes its root in guest RAM unless it has `writable: overlay` with a data \
     disk (MANIFEST.md, \"A writable root that keeps only the changes\"), and its other writes go \
     to the data disk (`data.size_mib`) or its own `storage:`; give the full one more room";

/// The words of the KVM and Mac engines' lines about a guest clock that crawls
/// (`hydo_engine_proto::crawl`, Milestone 452 and Milestone 469, tentative numbers): its note and
/// the SPIN that ends the run.
pub const CRAWL_WORDS: [&str; 2] = ["a crawling clock: ", "SPIN: the guest's clock moved "];

/// The KVM or Mac engine's line about a crawling guest clock in a run directory's engine logs,
/// without its `hydo-kvm: ` or `hydo-hvm: ` prefix: the SPIN's when there is one, else the
/// note's.
pub fn crawl_line(dir: &Path) -> Option<String> {
    let mut text = String::new();
    for f in ["engine.log", "one.engine.err", "boot.engine.err"] {
        if let Ok(b) = std::fs::read(dir.join(f)) {
            text.push_str(&String::from_utf8_lossy(&b));
            text.push('\n');
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    CRAWL_WORDS.iter().rev().find_map(|w| {
        lines.iter().find(|l| l.contains(w)).map(|l| {
            let l = l.trim();
            l.strip_prefix("hydo-kvm: ")
                .or_else(|| l.strip_prefix("hydo-hvm: "))
                .unwrap_or(l)
                .to_string()
        })
    })
}

/// What [`KNOWN_HAZARDS`] says about a log's text, the first entry whose words are all in it;
/// else what [`own_name_hazard`] says.
fn known_hazard(text: &str) -> Option<String> {
    KNOWN_HAZARDS
        .iter()
        .find(|(words, _)| words.iter().all(|w| text.contains(w)))
        .map(|(_, why)| why.to_string())
        .or_else(|| own_name_hazard(text))
        .or_else(|| address_space_hazard(text))
        .or_else(|| chroot_hazard(text))
}

/// Milestone 558 (tentative number): at most this many of a check's lines before the verdict's
/// line go into the diagnosis's summary, each at most [`CHECK_LINE_CHARS`] characters.
const CHECK_LINES: usize = 3;
const CHECK_LINE_CHARS: usize = 160;

/// Milestone 558 (tentative number): whether a line of a check's output says nothing about the
/// check's result: blank, an assertion record or a verdict line, the shell's trace (`+ cmd`), or a
/// tool's warning (`mysql: [Warning] Using a password on the command line interface can be
/// insecure.`, `WARNING: ...`).
fn check_noise(l: &str) -> bool {
    let t = l.trim();
    let low = t.to_ascii_lowercase();
    let warn = |x: &str| {
        x.starts_with("[warning]")
            || x.starts_with("warning:")
            || x.starts_with("warn:")
            || x.starts_with("[warn]")
            || x.starts_with("notice:")
    };
    t.is_empty()
        || t.starts_with("HYDO-ASSERT")
        || t.starts_with("HYDO-ORACLE")
        || t.starts_with("+ ")
        || warn(&low)
        || low
            .split_once(": ")
            .is_some_and(|(tool, rest)| !tool.contains(' ') && warn(rest))
}

/// Milestone 558 (tentative number): the lines that a failed check printed before the line that
/// the verdict quotes (`VIOLATION [<check>] <its last line>`), as words for the summary, or
/// nothing. A check often says what it found first and sums it up last: QloApps' check printed
/// `a room is booked twice for the same night: room 1 on 2027-03-01: orders 4,5,1,3,2` before
/// its last line `a night holds more bookings than rooms: ...`, and only result.json had it.
/// The check's output comes from the process ends of the run (`exits`), else from the check's
/// kept output (`commands/check-<check>.log` in the run directory `dir`).
fn check_before(exits: &[ProcessEnd], dir: &Path, core: &str) -> String {
    let Some(detail) = core
        .strip_prefix("VIOLATION [")
        .and_then(|r| r.split_once("] "))
        .map(|(_, d)| d.trim())
        .filter(|d| d.chars().count() >= 8)
    else {
        return String::new();
    };
    let mut outputs: Vec<String> = exits
        .iter()
        .rev()
        .filter_map(|p| p.output.clone())
        .collect();
    if let Ok(rd) = std::fs::read_dir(dir.join("commands")) {
        let mut files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains("check-") && n.ends_with(".log"))
            })
            .collect();
        files.sort();
        outputs.extend(
            files
                .iter()
                .filter_map(|f| std::fs::read(f).ok())
                .map(|b| strip_ansi(&String::from_utf8_lossy(&b))),
        );
    }
    for out in outputs {
        let lines: Vec<&str> = out
            .lines()
            .map(str::trim)
            .filter(|l| !check_noise(l))
            .collect();
        let Some(k) = lines
            .iter()
            .rposition(|l| l.starts_with(detail) || (l.len() >= 8 && detail.starts_with(l)))
        else {
            continue;
        };
        let mut before: Vec<&str> = Vec::new();
        for l in &lines[..k] {
            if !before.contains(l) && *l != lines[k] {
                before.push(l);
            }
        }
        if before.is_empty() {
            return String::new();
        }
        let shown: Vec<String> = before
            .iter()
            .take(CHECK_LINES)
            .map(|l| {
                let mut c: String = l.chars().take(CHECK_LINE_CHARS).collect();
                if l.chars().count() > CHECK_LINE_CHARS {
                    c.push_str("...");
                }
                format!("`{c}`")
            })
            .collect();
        let more = before.len().saturating_sub(CHECK_LINES);
        return format!(
            " (before that line the check printed {}{})",
            shown.join(" | "),
            if more > 0 {
                format!(" and {more} more lines")
            } else {
                String::new()
            }
        );
    }
    String::new()
}

/// Milestone 558 (tentative number): systemd's words when `systemctl` finds that process 1 has
/// another root than its own, and does nothing.
pub const IN_CHROOT: &str = "Running in chroot, ignoring command";

/// Milestone 558 (tentative number): a start script that starts its daemons with `service`,
/// `systemctl` or an init script, which hand over to `systemctl` in an image that has
/// `/run/systemd/system`. An image service of hydo's guest is a process of the guest after a
/// chroot, so `systemctl` sees process 1 with another root, says [`IN_CHROOT`], ends with status
/// 0, and starts nothing. Under Docker the container's program is process 1 of its own PID
/// namespace. QloApps' image started Apache with `service apache2 start`, and its port never
/// opened. The hazard quotes the log's line (and the `Invoking 'systemctl ...'` line before it).
fn chroot_hazard(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let at = lines.iter().position(|l| l.contains(IN_CHROOT))?;
    let quote = |l: &str| l.chars().take(160).collect::<String>();
    let before = &lines[at.saturating_sub(4)..at];
    let invoked = before
        .iter()
        .rev()
        .find(|l| l.contains("Invoking ") && l.contains("systemctl "))
        .or_else(|| {
            before
                .iter()
                .rev()
                .find(|l| l.contains("systemctl ") && !l.starts_with("Use "))
        })
        .map(|l| format!("`{}`, then ", quote(l)))
        .unwrap_or_default();
    Some(format!(
        "its start asked systemctl to start a daemon, and systemctl started nothing: \
         {invoked}`{}`. systemctl does nothing when process 1 has another root than its own, as \
         for an image service of hydo's guest outside a PID namespace of its own (`service`, \
         `invoke-rc.d` and init scripts hand over to systemctl when the image has \
         /run/systemd/system); under Docker the container's program is process 1. Give the \
         image service `pid_namespace: true` (MANIFEST.md, \"Process 1 of its own PID \
         namespace\"), which `hydo compose` sets when the Compose file or the image's command \
         starts daemons so and `hydo build --check` names when the image's entrypoint script \
         does",
        quote(lines[at])
    ))
}

/// Milestone 519 (tentative number): TCMalloc's words when it finds no room at the addresses it
/// places its memory at. TCMalloc (the allocator of MongoDB 8.0 and later) asks for each region
/// at an address up to 2^47 with `MAP_FIXED_NOREPLACE`, and aborts the program when 1,000 tries
/// fail.
const TCMALLOC_NO_ROOM: &str = "MmapAligned() failed";

/// Milestone 519 (tentative number): a program that TCMalloc aborted because the guest kernel
/// gives it too little virtual address space, and what to do. The Mac engine's guest kernels
/// before the fingerprint epoch 10 have 39 bits (512 GiB for a program): mongo:8.0 aborted at its
/// start there. x86_64 guests give a program 47 bits.
fn address_space_hazard(text: &str) -> Option<String> {
    if !text.contains(TCMALLOC_NO_ROOM) {
        return None;
    }
    let first = (0..=hydo_image::EPOCH + 1)
        .find(|&e| hydo_image::defaults(e, "arm64").arm64_va48)
        .unwrap_or(hydo_image::EPOCH + 1);
    let todo = if hydo_image::defaults(hydo_image::EPOCH, "arm64").arm64_va48 {
        format!(
            "build the image again with this hydo, whose images (the fingerprint epoch {}) boot \
             a kernel with 48 bits on the Mac",
            hydo_image::EPOCH
        )
    } else {
        format!(
            "on the Mac use a version whose allocator does not need it (MongoDB 7.0: mongo:7.0) \
             until hydo builds images at the fingerprint epoch {first}, whose Mac kernels have 48 \
             bits, or run the image on hvx or KVM (x86_64)"
        )
    };
    Some(format!(
        "TCMalloc (the allocator of MongoDB 8.0 and later) aborted it at its start: it places its \
         memory at addresses up to 2^47, and the Mac engine's guest kernels of images built before \
         the fingerprint epoch {first} (and of images with guest.proc_io: false) give a program 39 \
         bits of virtual address (512 GiB), so every placement fails (`MmapAligned() failed`; \
         x86_64 guests have 47 bits); {todo}"
    ))
}

/// Milestone 482 (tentative number): the words with which a program, or the library it calls,
/// reports a name it could not look up: Java's exception, glibc's and musl's texts of
/// getaddrinfo's errors (`EAI_NONAME`, `EAI_AGAIN`), Go's, Node's, Erlang's (RabbitMQ's `epmd
/// error for host ...: nxdomain`) and sudo's.
const LOOKUP_FAILED: &[&str] = &[
    "UnknownHostException",
    "Name or service not known",
    "Temporary failure in name resolution",
    "Name does not resolve",
    "Try again",
    "getaddrinfo",
    "no such host",
    "ENOTFOUND",
    "EAI_AGAIN",
    "nxdomain",
    "unable to resolve host",
];

/// Whether `line` names `name` as a word of its own (not inside a longer host name).
fn names_word(line: &str, name: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    line.match_indices(name).any(|(i, _)| {
        let before = line[..i].chars().next_back();
        let after = line[i + name.len()..].chars().next();
        !before.is_some_and(part) && !after.is_some_and(part)
    })
}

/// Milestone 482 (tentative number): a log line where a lookup of the guest's own host name
/// failed (`hvm` on the Mac engine, `(none)` on hvx and KVM), and what to do. Kafka's broker,
/// which resolves `InetAddress.getLocalHost()` for a listener on 0.0.0.0, stopped at its start
/// with `java.net.UnknownHostException: hvm: hvm: Try again`, because the manifest's own
/// /etc/hosts named the services and `localhost` only; Docker writes each container's host name
/// into its /etc/hosts.
fn own_name_hazard(text: &str) -> Option<String> {
    let names = [
        hydo_image::guest_hostname("arm64"),
        hydo_image::guest_hostname("x86_64"),
    ];
    let name = text.lines().find_map(|l| {
        if !LOOKUP_FAILED.iter().any(|w| l.contains(w)) {
            return None;
        }
        names.into_iter().find(|n| names_word(l, n))
    })?;
    Some(format!(
        "it looks up its own host name `{name}` (the guest's), which the guest's /etc/hosts does \
         not name, and stops (Java's InetAddress.getLocalHost(), which Kafka's broker calls for a \
         listener on 0.0.0.0, throws UnknownHostException; Docker writes each container's host \
         name into its /etc/hosts): add the line `{}` to root.text's /etc/hosts (`hydo compose` \
         writes it since Milestone 482; `hydo build --check` warns when it is missing), or, \
         when hydo writes /etc/hosts, set guest.hosts_own_name: true (the default from the \
         fingerprint epoch 9)",
        hydo_image::own_name_line_all().trim_end()
    ))
}

/// Milestone 428: put the known hazard of each service log in `logs` ((service, text)) first
/// among the likely causes, and into the summary, once each.
fn add_hazards<'a>(d: &mut Diagnosis, logs: impl Iterator<Item = (&'a str, &'a str)>) {
    let mut found = Vec::new();
    for (svc, text) in logs {
        if let Some(h) = known_hazard(text) {
            let why = format!("{svc}: {h}");
            if !d.likely.contains(&why) && !found.contains(&why) {
                found.push(why);
            }
        }
    }
    for why in found.into_iter().rev() {
        d.summary.push_str(&format!("; {why}"));
        d.likely.insert(0, why);
    }
}

/// Milestone 556 (tentative number): the words for a readiness check that went on in more than
/// one part (`ready_while_output:` gives a minute at a time while the output grows; a restart's
/// check starts short): the parts of the whole wait, else nothing.
fn waits_words(waits: &[u64]) -> String {
    if waits.len() < 2 {
        return String::new();
    }
    let parts: Vec<String> = waits.iter().map(|w| format!("{w} s")).collect();
    let (last, first) = parts.split_last().expect("two parts");
    format!(
        ", in checks of {} and {last} one after the other",
        first.join(", ")
    )
}

/// The words of a log line that name why a program stopped or cannot serve: the
/// [`ENVIRONMENT_WORDS`], and the levels that programs give such lines.
const CAUSE_LEVELS: &[&str] = &[
    "[emerg]",
    "[crit]",
    "[alert]",
    "fatal",
    "panic",
    "critical",
    ",ftl]",
    "gave up",
    "no space left on device",
    "disk was full",
];

/// At most this many cause lines of a service's log go into the summary.
const CAUSE_LINES: usize = 3;

/// Milestone 556 (tentative number): the lines of a service's log that name why it stopped or
/// cannot serve, first those that name a cause in its environment ([`ENVIRONMENT_WORDS`]), then
/// those of a fatal level ([`CAUSE_LEVELS`]); a line that repeats another but for its numbers
/// (a process id, a time) once; at most [`CAUSE_LINES`], each at most 200 characters, in the
/// log's order. Pretix's nginx stopped at its start with `[emerg] ... mkdir()
/// "/var/lib/nginx/body" failed (30: Read-only file system)` three times, and the summary of the
/// readiness check that waited 960 s quoted none of it.
pub fn cause_lines(log: &str) -> Vec<String> {
    let shape = |l: &str| -> String {
        l.chars()
            .map(|c| if c.is_ascii_digit() { '#' } else { c })
            .collect::<String>()
            .split('#')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("#")
    };
    let mut picked: Vec<(usize, String)> = Vec::new();
    let mut shapes: Vec<String> = Vec::new();
    let lines: Vec<&str> = log.lines().map(str::trim).collect();
    for words in [ENVIRONMENT_WORDS, CAUSE_LEVELS] {
        for (i, l) in lines.iter().enumerate() {
            if picked.len() >= CAUSE_LINES {
                break;
            }
            let low = format!(" {} ", l.to_lowercase());
            if !words.iter().any(|w| low.contains(w)) {
                continue;
            }
            let sh = shape(l);
            // the line's text without the time and the process before the message
            let key = sh
                .rsplit_once("] ")
                .map(|(_, r)| r.to_string())
                .unwrap_or_else(|| sh.clone());
            if shapes.contains(&key) || picked.iter().any(|(j, _)| *j == i) {
                continue;
            }
            shapes.push(key);
            let t: String = l.split_whitespace().collect::<Vec<_>>().join(" ");
            picked.push((i, t.chars().take(200).collect()));
        }
    }
    picked.sort();
    picked.into_iter().map(|(_, l)| l).collect()
}

/// The text of the service log that the run kept in its directory (`logs/<svc>.log`, and the
/// recovery boot's `logs/recovery-<svc>.log` before it when the verdict came there), else none.
fn kept_service_log(dir: &Path, svc: &str, recovery: bool) -> Option<String> {
    let read = |n: &str| {
        std::fs::read(dir.join(LOGS_DIR).join(format!("{n}.log")))
            .ok()
            .map(|b| strip_ansi(&String::from_utf8_lossy(&b)))
            .filter(|t| !t.trim().is_empty())
    };
    if recovery {
        if let Some(t) = read(&format!("recovery-{svc}")) {
            return Some(t);
        }
    }
    read(svc)
}

/// Milestone 556 (tentative number): [`refine`], then what the whole log of the failing service
/// that the run kept (`logs/<service>.log`, up to 64 KiB) says, where the evidence holds only its
/// last 3,000 bytes: a known hazard of the log (KurrentDB's `because the disk was full` came 30
/// lines before the log's end), the lines that name the cause of a start that did not pass
/// ([`cause_lines`]), and for a write to the read-only root, `writable: overlay`.
fn refine_at(d: &mut Diagnosis, dir: &Path) {
    refine(d);
    log_causes(d, dir);
}

fn log_causes(d: &mut Diagnosis, dir: &Path) {
    let Some(s) = d.service.clone() else { return };
    let recovery = d.verdict_at.as_ref().map(|p| p.conversation.as_str()) == Some("recovery");
    let Some(log) = kept_service_log(dir, &s, recovery).or_else(|| {
        d.evidence
            .iter()
            .find(|e| e.what == format!("the log of {s}"))
            .map(|e| e.text.clone())
    }) else {
        return;
    };
    // a known hazard that the evidence's tail did not show
    if let Some(h) = known_hazard(&log) {
        let why = format!("{s}: {h}");
        if !d.likely.contains(&why) {
            d.summary.push_str(&format!("; {why}"));
            d.likely.insert(0, why);
        }
    }
    let start = matches!(
        d.failure.as_str(),
        "service-not-ready" | "service-exited" | "restart"
    );
    if !start {
        return;
    }
    let causes: Vec<String> = cause_lines(&log)
        .into_iter()
        .filter(|l| !d.summary.contains(l.as_str()))
        .collect();
    if !causes.is_empty() {
        d.summary.push_str(&format!(
            "; its log names the cause: {}",
            causes.join(" | ")
        ));
    }
    // a write to the read-only root: a container's writable layer, as Docker gives every one
    let ro: Vec<&str> = log
        .lines()
        .filter(|l| l.to_ascii_lowercase().contains("read-only file system"))
        .collect();
    if let Some(first) = ro.first() {
        let dirs = crate::autogen::read_only_dirs(&ro.join("\n"));
        let at = match dirs.first() {
            Some(x) => format!(" ({x})"),
            None => String::new(),
        };
        let why = format!(
            "{s} wrote to its image's read-only root{at}: `{}`. Docker gives every container a \
             writable layer; give {s} `writable: overlay` in hydo/hydo.yaml (its root becomes \
             writable, with the changes on the data disk; MANIFEST.md, \"A writable root that \
             keeps only the changes\"), or a mount on that folder (`- {{tmpfs: true, dst: <folder>, \
             copy_up: true}}`, or a storage directory for data that must last)",
            first.trim().chars().take(200).collect::<String>()
        );
        if !d.likely.iter().any(|l| l.contains("writable: overlay")) {
            d.summary.push_str(&format!(
                "; {s} wrote to its read-only root: give it `writable: overlay` in hydo/hydo.yaml"
            ));
            d.likely.insert(0, why);
        }
    }
}

/// Sharpen the summary with what the evidence showed.
fn refine(d: &mut Diagnosis) {
    let logs: Vec<(String, String)> = d
        .evidence
        .iter()
        .filter_map(|e| {
            // Milestone 434: a command's output and the workload's output too (hydo-drive's
            // trial write prints the answer that names the cause)
            let who = match e
                .what
                .strip_prefix("the log of ")
                .or_else(|| e.what.strip_prefix(SETUP_LOG))
            {
                Some(s) => s.to_string(),
                None if e.what.starts_with(COMMAND_OUTPUT) || e.what == WORKLOAD_OUTPUT => {
                    e.what.clone()
                }
                None => return None,
            };
            Some((who, e.text.clone()))
        })
        .collect();
    add_hazards(d, logs.iter().map(|(s, t)| (s.as_str(), t.as_str())));
    if let Some(l) = d.kernel.iter().find(|l| l.contains("Killed process")) {
        let l = l.clone();
        d.likely
            .retain(|x| !x.contains("almost always the kernel's out-of-memory killer"));
        d.likely.insert(
            0,
            format!("the kernel's out-of-memory killer: {}", l.trim()),
        );
    }
    if matches!(
        d.failure.as_str(),
        "service-exited" | "service-setup" | "restart"
    ) {
        if let Some(s) = d.service.clone() {
            // Milestone 509 (tentative number): a failed `setup:` command is quoted from its own
            // output. Before, the line quoted only the service's log, which is empty before the
            // service starts, and a coding agent decoded the console's frames for a migration's
            // traceback that the run had read already.
            let setup = (d.failure == "service-setup")
                .then(|| {
                    d.evidence
                        .iter()
                        .find(|e| e.what == format!("{SETUP_LOG}{s}"))
                        .filter(|e| !last_lines(&e.text).is_empty())
                })
                .flatten();
            let (e, file, whose) = match setup {
                Some(e) => (
                    Some(e),
                    format!("{s}.setup.log"),
                    "its setup command's output",
                ),
                None => (
                    d.evidence
                        .iter()
                        .find(|e| e.what == format!("the log of {s}")),
                    format!("{s}.log"),
                    "its log",
                ),
            };
            if let Some(e) = e {
                let tail = last_lines(&e.text);
                if !tail.is_empty() {
                    d.summary.push_str(&format!(
                        "; {whose} ends: {} (the whole log: {LOGS_DIR}/{file} in the run directory)",
                        tail.join(" | ")
                    ));
                }
                let recovery = d.summary.contains(conv_words(Conv::Recovery));
                if let Some(cause) = recovery.then(|| environment_cause(&tail)).flatten() {
                    let why = format!(
                        "{s} did not start because of its environment, not because of lost data: its \
                         log ends with `{cause}` and names no damaged file, so this run does not show \
                         what the verdict's words \"committed data unrecoverable\" say; look at what \
                         {s} needs at its start (its mounts, owners and modes, programs and memory)"
                    );
                    d.summary.push_str(&format!("; {why}"));
                    d.likely.insert(0, why);
                }
                // Milestone 555 (tentative number): a file it refused that ends in zeros
                let zeros = d
                    .evidence
                    .iter()
                    .find(|z| z.what == format!("{REFUSED_END}{s}"))
                    .and_then(|z| zero_tail_cause(&s, &z.text, &e.text));
                if let Some((summary, likely)) = recovery.then_some(zeros).flatten() {
                    d.summary.push_str(&format!("; {summary}"));
                    d.likely.insert(0, likely);
                }
            }
        }
    }
    // Milestone 509 (tentative number): a provisioning that failed quotes its failed command's
    // own last lines. Before, the line said only "the provisioning command failed (exit status
    // 1)", and coding agents opened logs/command.<id>.log for the answer that named the cause
    // (`update template: 401 {"error":"Not authenticated"}`, a plan line of hydo-drive).
    if d.failure == "provision" {
        let quoted = d.evidence.iter().find_map(|e| {
            let id = e.what.strip_prefix(COMMAND_OUTPUT)?;
            let tail = last_lines(&strip_ansi(&e.text));
            (!tail.is_empty()).then(|| (id.to_string(), tail))
        });
        if let Some((id, tail)) = quoted {
            d.summary.push_str(&format!(
                "; the command {id} ends: {} (the whole output: {LOGS_DIR}/command.{id}.log in the run directory)",
                tail.join(" | ")
            ));
        }
    }
    if d.failure == "service-not-ready" {
        if let Some(e) = d
            .evidence
            .iter()
            .find(|e| e.what.starts_with("the readiness check"))
        {
            d.summary.push_str(&format!(
                "; run once at the end it gives status {} and prints: {}",
                e.status.unwrap_or(0),
                super::timeline::diff_cut(
                    if e.text.trim().is_empty() {
                        "(nothing)"
                    } else {
                        e.text.trim()
                    },
                    200
                )
            ));
        }
        if let Some(s) = &d.service {
            let want = format!("the log of {s}");
            if d.evidence.iter().any(|e| e.what == want) {
                d.summary.push_str(&format!(
                    "; its log: {LOGS_DIR}/{s}.log in the run directory"
                ));
            }
        }
    }
}

/// `hydo inspect diagnose <run dir> [--evidence]`.
pub fn cmd(ctx: &Ctx, rest: &[String]) -> Result<Value, Problem> {
    let mut a = Args::new(rest);
    let ev = a.flag("--evidence");
    let make = a.flag("--run");
    let problem = a.num("--problem")?;
    let dir = a.one("a run directory")?;
    a.done()?;
    if Path::new(&dir)
        .join(hydo_results::EXPLORATION_DOC)
        .is_file()
    {
        return explored(ctx, &dir, problem, make, ev);
    }
    if problem.is_some() || make {
        return Err(Problem::new(
            "usage",
            format!(
                "{dir}: --problem and --run take an exploration's folder (with exploration.json)"
            ),
            vec![format!("hydo inspect diagnose {dir}")],
        ));
    }
    diagnose_dir(ctx, &dir, ev, Vec::new())
}

/// The diagnosis of the run directory `dir`, with `notes` before its own next steps.
fn diagnose_dir(ctx: &Ctx, dir: &str, ev: bool, notes: Vec<String>) -> Result<Value, Problem> {
    let rec = Recorded::load(Path::new(dir))?;
    diagnose_rec(ctx, &rec, dir, ev, notes)
}

/// `hydo inspect diagnose <exploration> [--problem N] [--run]` (Milestone 324): problem N as
/// `hydo report` numbers it (default: the first problem with a failing run; since Milestone 531,
/// tentative number, the services' error lines can come first). An exploration keeps no run directory, so the
/// diagnosis reads, in this order: the run directory that the problem's `hydo run ... --out
/// <exploration>/runs/seed-<n>` made; the explorer's fresh replay of its failing run
/// (`replays/<tag>/`, made for a run that stopped with an error); the exploration's own
/// transcripts of the run (`consoles/<tag>.control.jsonl`). When none is there, it names the
/// command that makes the run directory, and `--run` makes it (one VM run) and reads it.
fn explored(ctx: &Ctx, dir: &str, n: Option<u64>, make: bool, ev: bool) -> Result<Value, Problem> {
    let p = Path::new(dir);
    let (doc, events) = match hydo_results::read_dir(p) {
        Ok(hydo_results::Results::Exploration {
            doc: Some(doc),
            events,
            ..
        }) => (doc, events),
        Ok(_) => {
            return Err(Problem::new(
                "no-run",
                format!("{dir}: the exploration has not finished"),
                vec![format!("hydo report {dir}")],
            ))
        }
        Err(e) => return Err(Problem::new("no-run", format!("{dir}: {e}"), vec![])),
    };
    let st = crate::htmlreport::exploration_story(p, &doc, events.as_ref(), dir);
    // the problems as `hydo report` numbers them; the services' error lines have no run
    let all = &st.items;
    let failing = all.iter().filter(|i| i.run_dir.is_some()).count();
    if failing == 0 {
        return Err(Problem::new(
            "usage",
            format!("{dir}: no run of the exploration failed: nothing to diagnose"),
            vec![format!("hydo report {dir}")],
        ));
    }
    let n = n.unwrap_or_else(|| {
        all.iter()
            .position(|i| i.run_dir.is_some())
            .map_or(1, |i| i as u64 + 1)
    });
    let Some(it) = n.checked_sub(1).and_then(|i| all.get(i as usize)) else {
        return Err(Problem::new(
            "usage",
            format!(
                "{dir}: problem {n}: the exploration has {} problem{} (hydo report numbers them)",
                all.len(),
                if all.len() == 1 { "" } else { "s" }
            ),
            vec![
                format!("hydo report {dir}"),
                format!("hydo inspect diagnose {dir} --problem 1"),
            ],
        ));
    };
    let (Some(run_dir), Some(command)) = (it.run_dir.clone(), it.run_command.clone()) else {
        return Err(Problem::new(
            "usage",
            format!(
                "{dir}: problem {n} has no failing run to diagnose: {}",
                it.problem.title
            ),
            vec![it.command.clone(), format!("hydo report {dir}")],
        ));
    };
    let title = format!("problem {n} ({})", it.problem.title);
    let others = if all.len() > 1 {
        vec![format!(
            "the exploration has {} problems: hydo inspect diagnose {dir} --problem <1-{}>",
            all.len(),
            all.len()
        )]
    } else {
        Vec::new()
    };
    // 1. the run directory that the problem's command made
    if Path::new(&run_dir).join(hydo_results::RUN_DOC).is_file() {
        let mut notes = vec![format!("{title}: its run directory {run_dir}")];
        notes.extend(others);
        return diagnose_dir(ctx, &run_dir, ev, notes);
    }
    // 2. the explorer's fresh replay of the failing run, with the failure it shows
    let tag = it.tag.clone().unwrap_or_default();
    let failure = doc
        .failures
        .iter()
        .find(|f| f.run.tag.as_deref() == Some(tag.as_str()));
    for t in doc
        .failures
        .iter()
        .filter(|f| f.signature == failure.map(|x| x.signature.clone()).unwrap_or_default())
        .filter_map(|f| f.run.tag.clone())
    {
        let r = p.join(crate::htmlreport::REPLAYS).join(&t);
        if let Ok(run) = hydo_results::reader::read_run(&r.join(hydo_results::RUN_DOC)) {
            let same = hydo_explore::report::sig_key(&run.verdict.text)
                == hydo_explore::report::sig_key(
                    &failure
                        .map(|f| f.run.verdict.text.clone())
                        .unwrap_or_default(),
                );
            if same && run.verdict.kind != "ok" {
                let rd = r.display().to_string();
                let mut notes = vec![format!(
                    "{title}: the explorer's replay of run {t} ({rd}), which failed the same way; \
                     a run directory of the problem's own schedule: {command}"
                )];
                notes.extend(others);
                return diagnose_dir(ctx, &rd, ev, notes);
            }
        }
    }
    // 3. the exploration's own transcripts of the run
    let run_doc = st
        .by_tag
        .get(&tag)
        .map(|r| (*r).clone())
        .or_else(|| failure.map(|f| f.run.clone()));
    let mut why = format!("{dir} keeps no run directory of {title}");
    let files = super::drive::RunFiles::explorer(&tag);
    let kept = p.join(files.transcript(Conv::Run)).is_file()
        || p.join(files.transcript(Conv::Recovery)).is_file();
    if !kept {
        why = format!(
            "{why}, and no control transcript of its run {tag} ({}; the scripted engine and \
             shell images keep none)",
            files.transcript(Conv::Run)
        );
    }
    if let Some(run) = run_doc.filter(|_| kept) {
        match Recorded::of(p, run, super::drive::RunFiles::explorer(&tag)) {
            Ok(rec) if !ev => {
                let mut notes = vec![format!(
                    "{title}: read from the exploration's own files of run {tag} \
                     (consoles/{tag}.*); a run directory of it, for hydo inspect start and \
                     --evidence: {command}"
                )];
                notes.extend(others.clone());
                // the other `hydo inspect` commands take a run directory, which this is not
                let v = diagnose_rec(ctx, &rec, dir, false, notes)?;
                let mut doc: DiagnosisDoc = serde_json::from_value(v).unwrap_or_default();
                doc.diagnosis
                    .next
                    .retain(|x| !x.starts_with("hydo inspect"));
                doc.diagnosis.next.push(format!(
                    "after that command: hydo inspect diagnose {run_dir} --evidence, hydo inspect \
                     start {run_dir} --at end"
                ));
                return Ok(serde_json::to_value(&doc).unwrap_or(Value::Null));
            }
            Ok(_) => {
                why = format!(
                    "{why}, and --evidence replays a run directory, which the exploration's own \
                     files of run {tag} are not"
                )
            }
            Err(e) => {
                why = format!(
                    "{why}, and its own files of run {tag} cannot be read: {}",
                    e.message
                )
            }
        }
    }
    // 4. make the run directory (one VM run), or say how
    if !make {
        return Err(Problem::new(
            "no-run",
            format!("{why}: make one with the command below, or run this again with --run"),
            vec![
                command,
                format!("hydo inspect diagnose {dir} --problem {n} --run"),
            ],
        ));
    }
    let image = doc
        .image
        .resolved
        .clone()
        .unwrap_or_else(|| doc.image.path.clone());
    let mut opts = crate::runs::RunOpts::of_eargs(doc.engine.args.as_deref().unwrap_or(&[]));
    if opts.vcpus.is_none() {
        opts.vcpus = doc.engine.vcpus.filter(|n| *n > 1).map(|n| n as u32);
    }
    let out = Path::new(&run_dir);
    let _ = std::fs::create_dir_all(out);
    if let Some(e) = &ctx.config.pool.scripted_engine {
        // the tests: the scripted engine's `one` mode leaves the run directory
        let ok = std::process::Command::new(e)
            .arg("one")
            .arg(out)
            .arg(&it.schedule)
            .env("HYDO_SCRIPTED_IMAGE", &image)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err(Problem::new(
                "no-run",
                format!("{}: the scripted engine failed", e.display()),
                vec![],
            ));
        }
        let mut notes = vec![format!("{title}: ran {command}")];
        notes.extend(others);
        return diagnose_dir(ctx, &run_dir, ev, notes);
    }
    match crate::runs::try_run_to_dir(
        ctx,
        Path::new(&image),
        doc.image.sha256.clone(),
        &it.schedule,
        out,
        &opts,
    ) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return Err(Problem::new(
                "no-run",
                format!("{command}: the run gave no result (engine.log in {run_dir})"),
                vec![],
            ))
        }
        Err(e) => return Err(Problem::new("no-run", format!("{command}: {e}"), vec![])),
    }
    let mut notes = vec![format!("{title}: ran {command}")];
    notes.extend(others);
    diagnose_dir(ctx, &run_dir, ev, notes)
}

fn diagnose_rec(
    ctx: &Ctx,
    rec: &Recorded,
    dir: &str,
    ev: bool,
    notes: Vec<String>,
) -> Result<Value, Problem> {
    let mut d = match host(rec) {
        Some(d) => d,
        None => {
            return Err(Problem::new(
                "usage",
                format!(
                    "the run passed ({}): nothing to diagnose",
                    rec.doc.verdict.text
                ),
                vec![
                    format!("hydo inspect events {dir}"),
                    format!("hydo inspect start {dir} --at end"),
                ],
            ))
        }
    };
    if ev {
        d = with_evidence(ctx, rec, d).0;
        d.next.retain(|n| !n.contains("--evidence"));
    }
    add_stacks_line(&mut d, &rec.dir);
    // what an exploration's diagnosis read, first (Milestone 324)
    if !notes.is_empty() {
        let mut next = notes;
        next.append(&mut d.next);
        d.next = next;
    }
    let doc = DiagnosisDoc {
        run_dir: rec.dir.display().to_string(),
        verdict: rec.doc.verdict.clone(),
        diagnosis: d,
        ..DiagnosisDoc::default()
    };
    Ok(serde_json::to_value(&doc).unwrap_or(Value::Null))
}

/// `hydo run`'s diagnosis of a run it just made: the host layer always, the evidence for an
/// ERROR or TIMEOUT unless `evidence` is off. None for a passing run or a directory without
/// transcripts.
pub fn for_run(ctx: &Ctx, dir: &Path, evidence_on: bool) -> Option<Diagnosis> {
    let rec = Recorded::load(dir).ok()?;
    let mut d = host(&rec)?;
    // Milestone 428: the services' logs that the run kept (`guest.violation_logs`, the error-log
    // scan's reads), without a replay
    let kept = kept_logs(dir);
    add_hazards(&mut d, kept.iter().map(|(s, t)| (s.as_str(), t.as_str())));
    // Milestone 449: a run that the engine ended (its exit budget, a SPIN) has no stop where a
    // replay could read in the guest; the logs read from the guest's memory at the engine's end
    // are what it has, and the diagnosis names them (Firefly III's boot in campaign O had none)
    if rec.end().is_none() && rec.doc.verdict.kind == "error" && !kept.is_empty() {
        let names: Vec<String> = kept
            .iter()
            .map(|(s, _)| format!("{LOGS_DIR}/{s}.log"))
            .collect();
        d.summary.push_str(&format!(
            "; what the services wrote last, read from the guest's memory where the engine \
             ended the run: {} in the run directory",
            names.join(", ")
        ));
    }
    // Milestone 466: what each vCPU ran where the engine ended the run, and the threads that
    // waited for a vCPU, from the stacks the run read there (MySQL's InnoDB threads that spun
    // on KVM, and mysqld's loop on times() on the Mac, were named by hand from traces before)
    add_stacks_line(&mut d, dir);
    // Milestone 452 (tentative number): the KVM engine's line about a guest clock that crawled
    // (the Mac engine's too since Milestone 469, tentative number)
    // while a program computed between VM exits (Syncthing's hashing benchmark at its start)
    if let Some(l) = crawl_line(dir) {
        d.likely.insert(0, l);
    }
    // a violation in the recovery boot whose consoles carry no agent lines (hvx): only the
    // replay can tell a service that did not come back from lost data (Milestone 192)
    let blind_recovery = rec.doc.verdict.kind == "violation"
        && rec.end().map(|t| t.conv) == Some(Conv::Recovery)
        && !agent_events(&rec)
            .iter()
            .any(|a| a.conv == Conv::Recovery && matches!(a.kind, "exit" | "done" | "probe"));
    // a violation that names a service which did not start again (`service cannot recover ...
    // (S)`): its log says why, and only the replay reads it
    let named =
        rec.doc.verdict.kind == "violation" && verdict_service(&rec.doc.verdict.text).is_some();
    // Milestone 367: every violation, so that a check that failed while every service ran keeps
    // the services' logs in `logs/` too (the NSQ onboarding needed a `hydo inspect` session for
    // nsqd's log and its log before the restart)
    let violation = rec.doc.verdict.kind == "violation";
    if evidence_on && (rec.doc.verdict.kind == "error" || blind_recovery || named || violation) {
        // Milestone 463 (tentative number): the services' logs and the agent's events that the run
        // kept are the evidence when they explain the failure; the replay boots the guest again
        // only for what is missing or only in the guest, and the note says which
        let why = match replay_reason(&rec, &d, &kept) {
            None => {
                from_kept(&rec, &mut d, &kept);
                return Some(d);
            }
            Some(why) => why,
        };
        let (d2, ev) = with_evidence(ctx, &rec, d);
        d = d2;
        if d.evidence_status == "collected" {
            d.evidence_note = Some(format!(
                "{}; replayed because {why}",
                d.evidence_note.take().unwrap_or_default()
            ));
        }
        d.next.retain(|n| !n.contains("--evidence"));
        // keep what the replay saw of the agent when the consoles do not have it (hvx), so that
        // `hydo inspect events` shows the exits and readiness checks without another replay
        let console = agent_events(&rec);
        if !ev.is_empty()
            && !console
                .iter()
                .any(|a| matches!(a.kind, "exit" | "done" | "probe"))
        {
            let _ = std::fs::write(
                dir.join(super::timeline::AGENT_EVENTS),
                super::timeline::agent_events_file(&ev),
            );
        }
    }
    Some(d)
}

/// Milestone 463 (tentative number): why the diagnosis of a failed run must replay it, or None
/// when what the run kept explains the failure: the agent's events (on the console, or kept in
/// `agent-events.jsonl`), the log of the service that failed (of every service the run started,
/// when no service is named), and a failure that needs nothing that only the guest has. A run
/// without a recorded end cannot be replayed, and its evidence says so as before.
fn replay_reason(rec: &Recorded, d: &Diagnosis, kept: &[(String, String)]) -> Option<String> {
    if rec.end().is_none() {
        return Some("the run has no recorded end".into());
    }
    let events = rec
        .files
        .agent_events()
        .is_some_and(|f| rec.dir.join(f).is_file())
        || agent_events(rec)
            .iter()
            .any(|a| matches!(a.kind, "exit" | "done" | "probe" | "refused"));
    if !events {
        return Some(
            "the run kept no agent events (on hvx the console has none), so it is not known \
             which processes ended"
                .into(),
        );
    }
    let recovery = rec.end().map(|t| t.conv) == Some(Conv::Recovery);
    // after the verdict the run read every service's log (`guest.violation_logs`): a service
    // without a kept log wrote nothing
    let all_read = logs_read_after_verdict(rec);
    let has_log = |s: &str| all_read || kept_log_of(kept, s, recovery).is_some();
    match &d.service {
        Some(s) if !has_log(s) => return Some(format!("the run kept no log of {s}")),
        Some(_) => {}
        None => {
            let missing: Vec<String> = service_names(rec)
                .into_iter()
                .filter(|s| !has_log(s))
                .collect();
            if !missing.is_empty() {
                return Some(format!("the run kept no log of {}", missing.join(", ")));
            }
        }
    }
    let svc = d.service.as_deref().unwrap_or("the service");
    // Milestone 555 (tentative number): the bytes of a file that the service refused after a
    // power cut are only on the guest's disk
    let refused = refused_after_cut(rec, d, kept);
    if !refused.is_empty() {
        return Some(format!(
            "only the guest has the bytes of {} that {svc} refused after the power cut",
            refused.join(", ")
        ));
    }
    match d.failure.as_str() {
        "service-exited" | "restart" | "violation" => None,
        "service-not-ready" => Some(format!(
            "only the guest can run the readiness check of {svc} once"
        )),
        "service-setup" => Some(format!("the setup log of {svc} is only in the guest")),
        "provision" => Some("the provisioning's log is only in the guest".into()),
        f => Some(format!(
            "a failure of the kind {f} needs the guest's processes, memory and kernel messages \
             at the verdict"
        )),
    }
}

/// Whether the conversation of the run's verdict read a service's log after the verdict
/// (`guest.violation_logs`, Milestone 428, which reads every service's log then): the services'
/// logs are the files that their spawns name in `HYDO_LOG`.
fn logs_read_after_verdict(rec: &Recorded) -> bool {
    let Some(end) = rec.end() else {
        return false;
    };
    let mut paths: Vec<String> = Vec::new();
    for c in Conv::ALL {
        for s in sends(rec, c).values().filter(|s| s.op == "spawn") {
            let env: Vec<&str> = s
                .json
                .get("env")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let svc = s.h.as_deref().unwrap_or("");
            if !env.iter().any(|e| e.strip_prefix("HYDO_SVC=") == Some(svc)) {
                continue;
            }
            if let Some(out) = s.json.get("stdout").and_then(Value::as_str) {
                if env.iter().any(|e| e.strip_prefix("HYDO_LOG=") == Some(out)) {
                    paths.push(out.to_string());
                }
            }
        }
    }
    let Some(t) = rec.transcript(end.conv) else {
        return false;
    };
    let mut after = false;
    for r in &t.records {
        match r {
            hydo_control::Record::Report { line, .. } if line.starts_with("HYDO-ORACLE: ") => {
                after = true
            }
            hydo_control::Record::Send { bytes, .. } if after => {
                let v: Value = serde_json::from_str(bytes.trim_start_matches('\u{18}').trim_end())
                    .unwrap_or(Value::Null);
                if v.get("op").and_then(Value::as_str) == Some("read")
                    && v.get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|p| paths.iter().any(|x| x == p))
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// The text of service `svc`'s log that the run kept: the recovery boot's
/// (`recovery-<svc>.log`) when the verdict came there, else the run's.
fn kept_log_of<'a>(kept: &'a [(String, String)], svc: &str, recovery: bool) -> Option<&'a str> {
    let find = |n: &str| {
        kept.iter()
            .find(|(k, t)| k == n && !t.trim().is_empty())
            .map(|(_, t)| t.as_str())
    };
    if recovery {
        if let Some(t) = find(&format!("recovery-{svc}")) {
            return Some(t);
        }
    }
    find(svc)
}

/// Milestone 463 (tentative number): the evidence from the services' logs that the run kept,
/// without a replay ([`replay_reason`] found them enough): each log as "the log of S", the
/// failing service's first, and the conclusions that [`refine`] draws from them.
fn from_kept(rec: &Recorded, d: &mut Diagnosis, kept: &[(String, String)]) {
    let recovery = rec.end().map(|t| t.conv) == Some(Conv::Recovery);
    let mut names: Vec<String> = kept
        .iter()
        .map(|(k, _)| k.trim_start_matches("recovery-").to_string())
        .filter(|k| !k.ends_with(".before-restart") && !k.ends_with(".setup"))
        .collect();
    if let Some(s) = &d.service {
        names.retain(|n| n != s);
        names.insert(0, s.clone());
    }
    let mut seen: Vec<String> = Vec::new();
    for svc in names {
        if seen.contains(&svc) {
            continue;
        }
        let Some(text) = kept_log_of(kept, &svc, recovery) else {
            continue;
        };
        let file = if recovery && kept.iter().any(|(k, _)| *k == format!("recovery-{svc}")) {
            format!("recovery-{svc}")
        } else {
            svc.clone()
        };
        // the runner's note of the bytes it left out is no line of the log
        let (head_cut, body) = match text.split_once('\n') {
            Some((first, rest)) if first.starts_with("[hydo: the first ") => (true, rest),
            _ => (false, text),
        };
        let clean = strip_ansi(body);
        let (t, cut) = evidence_tail(&clean);
        d.evidence.push(Evidence {
            what: format!("the log of {svc}"),
            source: format!("{LOGS_DIR}/{file}.log"),
            text: t,
            bytes: clean.len() as u64,
            truncated: head_cut || cut,
            status: None,
        });
        seen.push(svc);
    }
    // Milestone 509 (tentative number): a failed setup command's output that an earlier
    // diagnosis kept
    for (k, text) in kept {
        if let Some(svc) = k.strip_suffix(".setup") {
            let clean = strip_ansi(text);
            let (t, cut) = evidence_tail(&clean);
            d.evidence.push(Evidence {
                what: format!("{SETUP_LOG}{svc}"),
                source: format!("{LOGS_DIR}/{k}.log"),
                text: t,
                bytes: clean.len() as u64,
                truncated: cut,
                status: None,
            });
        }
    }
    d.evidence_status = "kept".into();
    d.evidence_note = Some(format!(
        "read from what the run kept, without a replay: the agent's events and the services' \
         logs ({LOGS_DIR}/ in the run directory); `hydo inspect diagnose {} --evidence` replays \
         the run for the kernel's messages, memory and processes in the guest",
        rec.dir.display()
    ));
    refine_at(d, &rec.dir);
}

/// Milestone 466: [`stacks_line`] first among the conclusions, and the command of every stack.
fn add_stacks_line(d: &mut Diagnosis, dir: &Path) {
    // Milestone 484 (tentative number): what the guest did in the last exits of a phase that
    // used up the engine's exit budget, first: what the class means and what to do, then the
    // numbers and where the exits came from
    let budget = budget_lines(dir);
    if let Some(l) = stacks_line(dir) {
        // no session starts in a run that the engine ended
        d.next.retain(|n| !n.contains("hydo inspect start "));
        d.likely.insert(0, l);
        d.next
            .insert(0, format!("hydo inspect stacks {} --text", dir.display()));
    }
    if let Some((why, what)) = budget {
        d.likely.insert(0, what);
        d.likely.insert(0, why);
    }
}

/// Milestone 484 (tentative number): the two lines of the diagnosis about a phase that used up
/// the engine's exit budget, from `budget-at-end.json`: the class with its advice, and what the
/// last exits measured with where they came from. None for a run without the file.
fn budget_lines(dir: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(dir.join(hydo_control::resources::BUDGET_AT_END)).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let at = v
        .get("point")
        .and_then(Value::as_str)
        .map(|p| format!(" (stop {p})"))
        .unwrap_or_default();
    Some((
        format!("the exit budget{at}: {}", s("advice")),
        format!("{}; {}", s("measured"), s("sources")),
    ))
}

/// Milestone 466: the line of the diagnosis about the stacks where the engine ended the run
/// (`stacks-at-end.json`); None for a run without them.
fn stacks_line(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(hydo_control::resources::STACKS_AT_END)).ok()?;
    let a: hydo_results::Inspect = serde_json::from_str(&text).ok()?;
    let s = a.stacks.as_ref()?;
    let at =
        a.at.as_ref()
            .map(|p| format!(" (stop {})", p.point))
            .unwrap_or_default();
    Some(format!(
        "where the engine ended the run{at}: {}",
        hydo_contracts::stacks::vcpu_summary(s)?
    ))
}

/// The services' logs a run kept in `logs/` ((service, text)), by name; none for a run without.
fn kept_logs(dir: &Path) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir.join(LOGS_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let svc = name.strip_suffix(".log")?.to_string();
            let text = std::fs::read(e.path()).ok()?;
            Some((svc, String::from_utf8_lossy(&text).into_owned()))
        })
        .collect();
    v.sort();
    v
}

/// `hydo explain --why` (Milestone 412): the services' logs (`logs/`) of any run, a passing one
/// too, and the agent's events (`agent-events.jsonl`) when the consoles do not carry them (hvx),
/// read by one replay to the run's end. Ok(false): the directory had both, and nothing ran.
pub fn keep_evidence(ctx: &Ctx, dir: &Path) -> Result<bool, String> {
    let rec = Recorded::load(dir).map_err(|p| p.message)?;
    let has_agent = agent_events(&rec)
        .iter()
        .any(|a| matches!(a.kind, "exit" | "done" | "probe"));
    let kept = has_agent || dir.join(super::timeline::AGENT_EVENTS).is_file();
    if kept && dir.join(LOGS_DIR).is_dir() {
        return Ok(false);
    }
    let mut d = host(&rec).unwrap_or_default();
    let ev = evidence(ctx, &rec, &mut d);
    if d.evidence_status != "collected" {
        return Err(d
            .evidence_note
            .unwrap_or_else(|| "the replay read nothing".into()));
    }
    if !ev.is_empty() && !has_agent {
        std::fs::write(
            dir.join(super::timeline::AGENT_EVENTS),
            super::timeline::agent_events_file(&ev),
        )
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(true)
}

/// `hydo inspect diagnose --text` (Milestone 363): the diagnosis in lines for people. Before, the
/// view was the JSON document with line breaks (the 0.6.0 trial).
pub fn text(d: &DiagnosisDoc) -> String {
    let g = &d.diagnosis;
    let mut o = String::new();
    let mut line = |k: &str, v: &str| {
        if !v.is_empty() {
            o.push_str(&format!("{k}: {v}\n"));
        }
    };
    line("Run", &d.run_dir);
    line("Verdict", &d.verdict.text);
    line("Why it failed", &g.summary);
    let failure = match &g.service {
        Some(s) => format!("{} ({s})", g.failure),
        None => g.failure.clone(),
    };
    line("What failed", &failure);
    if let Some(p) = &g.verdict_at {
        line(
            "Where",
            &format!(
                "{} (hydo inspect start {} --at {})",
                p.point, d.run_dir, p.point
            ),
        );
    }
    if let Some(p) = &g.process {
        line("The process", &process_words(p));
        if let Some(out) = p.output.as_deref().filter(|t| !t.trim().is_empty()) {
            for l in out.lines() {
                o.push_str(&format!("  | {l}\n"));
            }
        }
    }
    if let Some(p) = &g.probe {
        let mut w = format!(
            "{}: `{}` ended `{}` after {} tr{}",
            p.service,
            p.command,
            p.why,
            p.tries,
            if p.tries == 1 { "y" } else { "ies" }
        );
        if let Some(st) = p.last_status {
            w.push_str(&format!(", the last with status {st}"));
        }
        if let Some(s) = p.deadline_s {
            w.push_str(&format!(", within {s} s"));
        }
        o.push_str(&format!("The readiness check: {w}\n"));
    }
    let others: Vec<&ProcessEnd> = g
        .exits
        .iter()
        .filter(|e| g.process.as_ref().is_none_or(|p| p.handle != e.handle))
        .collect();
    if !others.is_empty() {
        o.push_str("Other processes that ended with an error:\n");
        for e in others {
            o.push_str(&format!("  - {}\n", process_words(e)));
        }
    }
    if !g.likely.is_empty() {
        o.push_str("Likely:\n");
        for l in &g.likely {
            o.push_str(&format!("  - {l}\n"));
        }
    }
    if !g.kernel.is_empty() {
        o.push_str("The kernel's messages:\n");
        for l in &g.kernel {
            o.push_str(&format!("  | {l}\n"));
        }
    }
    let ev = match &g.evidence_note {
        Some(n) => format!("{} ({n})", g.evidence_status),
        None => g.evidence_status.clone(),
    };
    // Milestone 463 (tentative number): `kept` is read from the run's own files, not the guest
    let from = if g.evidence_status == "kept" {
        "the run's files"
    } else {
        "the guest"
    };
    o.push_str(&format!("Evidence from {from}: {ev}\n"));
    for e in &g.evidence {
        o.push_str(&format!(
            "  {} ({}, {} bytes{}{}):\n",
            e.what,
            e.source,
            e.bytes,
            if e.truncated { ", only a part" } else { "" },
            e.status
                .map(|s| format!(", status {s}"))
                .unwrap_or_default()
        ));
        for l in e.text.lines() {
            o.push_str(&format!("  | {l}\n"));
        }
    }
    if !g.next.is_empty() {
        o.push_str("Next:\n");
        for n in &g.next {
            o.push_str(&format!("  {n}\n"));
        }
    }
    o
}

/// How a process ended, in one line: `nsqd ended with status 137 (SIGKILL, sent by hydo) at
/// run:41: /nsqd --data-path=/data`.
fn process_words(p: &ProcessEnd) -> String {
    let mut w = format!("{} ended with status {}", p.handle, p.status);
    let mut why: Vec<String> = Vec::new();
    if let Some(n) = p.signal_name.clone().or(p.signal.map(|s| s.to_string())) {
        why.push(match p.signal_by_hydo {
            Some(true) => format!("SIG{n}, sent by hydo"),
            Some(false) => format!("SIG{n}, not sent by hydo"),
            None => format!("SIG{n}"),
        });
    }
    if p.timed_out == Some(true) {
        why.push("its time limit ended it".into());
    }
    if !why.is_empty() {
        w.push_str(&format!(" ({})", why.join(", ")));
    }
    if let Some(at) = &p.at {
        w.push_str(&format!(" at {}", at.point));
    }
    if let Some(c) = p.command.as_deref().filter(|c| !c.is_empty()) {
        w.push_str(&format!(": {c}"));
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 363: `--text` prints the diagnosis in lines, not its JSON.
    #[test]
    fn the_text_view_is_lines_for_people() {
        let d = DiagnosisDoc {
            run_dir: "hydo-out/explore/runs/seed-3".into(),
            verdict: hydo_results::Verdict {
                kind: "violation".into(),
                text: "VIOLATION [jobs.acked-outcome] m0 was acknowledged and has no final state"
                    .into(),
                ..Default::default()
            },
            diagnosis: Diagnosis {
                summary: "A check failed; no process failed.".into(),
                failure: "violation".into(),
                verdict_at: Some(RunPoint {
                    point: "run:41".into(),
                    conversation: "run".into(),
                    stop: 41,
                    at: None,
                }),
                exits: vec![ProcessEnd {
                    handle: "nsqd".into(),
                    command: Some("/nsqd --data-path=/data".into()),
                    status: 137,
                    signal: Some(9),
                    signal_name: Some("KILL".into()),
                    signal_by_hydo: Some(true),
                    ..Default::default()
                }],
                likely: vec!["hydo killed nsqd (the schedule's kill).".into()],
                evidence_status: "not-collected".into(),
                evidence_note: Some("--evidence replays the run".into()),
                next: vec!["hydo inspect start hydo-out/explore/runs/seed-3 --at end".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let t = text(&d);
        assert!(!t.contains('{'), "{t}");
        for want in [
            "Verdict: VIOLATION [jobs.acked-outcome] m0 was acknowledged",
            "Why it failed: A check failed; no process failed.\n",
            "Where: run:41 (hydo inspect start hydo-out/explore/runs/seed-3 --at run:41)\n",
            "  - nsqd ended with status 137 (SIGKILL, sent by hydo): /nsqd --data-path=/data\n",
            "Likely:\n  - hydo killed nsqd (the schedule's kill).\n",
            "Evidence from the guest: not-collected (--evidence replays the run)\n",
            "Next:\n  hydo inspect start hydo-out/explore/runs/seed-3 --at end\n",
        ] {
            assert!(t.contains(want), "{want:?}\n{t}");
        }
        // the view of `hydo inspect diagnose --text` is this text
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(super::super::view(&v), t);
    }

    #[test]
    fn services_in_verdicts() {
        assert_eq!(
            verdict_service("HYDO-ORACLE: ERROR service start (medusa)").as_deref(),
            Some("medusa")
        );
        assert_eq!(
            verdict_service("HYDO-ORACLE: ERROR tigerbeetle_0 restart failed").as_deref(),
            Some("tigerbeetle_0")
        );
        assert_eq!(
            verdict_service("HYDO-ORACLE: ERROR restart after the faults (redis)").as_deref(),
            Some("redis")
        );
        assert_eq!(
            verdict_service(
                "HYDO-ORACLE: VIOLATION service cannot recover (committed data unrecoverable) (tb_0)"
            )
            .as_deref(),
            Some("tb_0")
        );
        assert_eq!(
            verdict_service("HYDO-ORACLE: VIOLATION service cannot recover after the faults (db)")
                .as_deref(),
            Some("db")
        );
        assert_eq!(
            verdict_service(
                "HYDO-ORACLE: VIOLATION [upgrade.started] etcd1 did not start on version 3.6.0 \
                 before step 5 (it ran 3.5.5)"
            )
            .as_deref(),
            Some("etcd1")
        );
        assert_eq!(
            verdict_service(
                "HYDO-ORACLE: VIOLATION service cannot recover (committed data unrecoverable)"
            ),
            None
        );
        assert_eq!(
            verdict_service(
                "HYDO-ORACLE: VIOLATION service stopped in a run without faults (tigerbeetle_0)"
            )
            .as_deref(),
            Some("tigerbeetle_0")
        );
        // Milestone 355: a storage fault's restart names its reason
        let lost = "HYDO-ORACLE: ERROR kv2 restart failed (after its power loss)";
        assert_eq!(verdict_service(lost).as_deref(), Some("kv2"));
        assert_eq!(restart_reason(lost), Some("after its power loss"));
        assert_eq!(
            verdict_service("HYDO-ORACLE: ERROR n1 restart failed (its files were corrupted)")
                .as_deref(),
            Some("n1")
        );
        assert_eq!(
            restart_reason("HYDO-ORACLE: ERROR tigerbeetle_0 restart failed"),
            None
        );
        assert_eq!(verdict_service("HYDO-ORACLE: ERROR provision failed"), None);
        assert_eq!(verdict_service("HYDO-ORACLE: VIOLATION [x] y"), None);
    }

    /// Milestone 348: the composed commands whose output the evidence reads.
    #[test]
    fn a_failed_command_is_named_by_its_end_report() {
        assert_eq!(
            failed_command("HYDO-CMD end i=12 cmd=parallel_driver_write rc=1 ms=40 status=failed"),
            Some(("parallel_driver_write".into(), "log.12".into()))
        );
        assert_eq!(
            failed_command("HYDO-CMD end i=e2 cmd=eventually_drain rc=143 ms=9000"),
            Some(("eventually_drain".into(), "log.e2".into()))
        );
        assert_eq!(
            failed_command("HYDO-CMD end i=3 cmd=anytime_read rc=0 ms=10 status=ok"),
            None
        );
        assert_eq!(failed_command("HYDO-CMD start i=3 kind=x cmd=y"), None);
        // a word that could leave the composer's folder is not read
        assert_eq!(failed_command("HYDO-CMD end i=../x cmd=y rc=1 ms=1"), None);
    }

    #[test]
    fn memory_is_summed_per_service_by_the_log_its_processes_write() {
        let svcs = vec![
            ("db".to_string(), "/tmp/hydo/db.log".to_string()),
            ("api".to_string(), "/tmp/hydo/api.log".to_string()),
            ("idle".to_string(), "/tmp/hydo/idle.log".to_string()),
        ];
        let out = "2048 1024 /tmp/hydo/db.log\n\
                   512 500 /tmp/hydo/db.log\n\
                   4096 4000 /tmp/hydo/api.log\n\
                   9999 9999 /dev/console\n\
                   77 77 /tmp/hydo-inspect/out\n";
        let m = memory_of(&svcs, out);
        assert_eq!(
            m.iter()
                .map(|x| (x.service.as_str(), x.peak_kib, x.now_kib, x.processes))
                .collect::<Vec<_>>(),
            [
                ("db", 2560, 1524, 2),
                ("api", 4096, 4000, 1),
                ("idle", 0, 0, 0)
            ]
        );
        assert!(memory_script("/bin/busybox").contains("/bin/busybox readlink $p/fd/1"));
        // Milestone 485: the guest's MemTotal and MemAvailable, which memory_of leaves out
        let out = "100 90 /tmp/hydo/db.log\nmeminfo 1955000 1200000\n";
        assert_eq!(meminfo_of(out), Some((1_955_000, 1_200_000)));
        assert_eq!(memory_of(&svcs, out)[0].peak_kib, 100);
        assert_eq!(meminfo_of("1 1 /tmp/hydo/db.log\n"), None);
        assert!(memory_script("/bin/busybox").contains("/proc/meminfo"));
    }

    /// Milestone 316: a service that does not start in the recovery boot because of its
    /// environment is not said to have lost its data; damaged data keeps the verdict's words.
    #[test]
    fn a_recovery_start_that_fails_on_its_environment_claims_no_lost_data() {
        let d = |log: &str, conv: Conv| {
            let mut d = Diagnosis {
                summary: format!(
                    "db exited while it started {}, before its readiness check passed (exit status 1)",
                    conv_words(conv)
                ),
                failure: "service-exited".into(),
                service: Some("db".into()),
                evidence: vec![Evidence {
                    what: "the log of db".into(),
                    source: "/tmp/hydo/db.log".into(),
                    text: log.into(),
                    bytes: log.len() as u64,
                    truncated: false,
                    status: None,
                }],
                ..Default::default()
            };
            refine(&mut d);
            d
        };
        let shm = "LOG:  database system was interrupted\n\
                   FATAL:  could not open shared memory segment \"/PostgreSQL.1\": Permission denied\n\
                   LOG:  database system is shut down\n";
        let got = d(shm, Conv::Recovery);
        assert!(
            got.summary.contains(
                "db did not start because of its environment, not because of lost data: its log \
                 ends with `FATAL: could not open shared memory segment \"/PostgreSQL.1\": \
                 Permission denied`"
            ),
            "{}",
            got.summary
        );
        assert!(got.likely[0].starts_with("db did not start because of its environment"));
        // a damaged file: the verdict's words stand
        let lying = "chown: cannot access '/var/lib/postgresql/data/base/5/2600': Structure needs cleaning\n\
                     chown: /var/lib/postgresql/data: Permission denied\n";
        let got = d(lying, Conv::Recovery);
        assert!(!got.summary.contains("environment"), "{}", got.summary);
        assert!(got.likely.is_empty());
        // a missing file counts as lost data (a lying disk loses files)
        let gone = "open /data/wal/0001: no such file or directory\npermission denied\n";
        assert!(!d(gone, Conv::Recovery).summary.contains("environment"));
        // the first boot's start has no claim about data to correct
        assert!(!d(shm, Conv::Boot).summary.contains("environment"));
        assert_eq!(environment_cause(&[]), None);
    }

    /// Milestone 555 (tentative number): a service that refused a file in the recovery boot
    /// after a power cut, whose end the replay found to be zeros, gets the cause and the way to
    /// test past it; the verdict's words stay.
    #[test]
    fn a_refused_file_that_ends_in_zeros_after_a_cut_is_named() {
        let redis = "388:M 24 Dec 2026 00:01:34.458 * DB loaded from base file appendonly.aof.1.base.rdb: 0.000 seconds\n\
                     388:M 24 Dec 2026 00:01:34.458 # Bad file format reading the append only file appendonly.aof.1.incr.aof: make a backup of your AOF file, then use ./redis-check-aof --fix <filename.manifest>\n";
        assert_eq!(refused_files(redis), ["appendonly.aof.1.incr.aof"]);
        assert_eq!(
            refused_files("FATAL: checksum mismatch in /data/db/wal.0003.log (x)\n"),
            ["wal.0003.log"]
        );
        assert!(refused_files("ready to accept connections on 0.0.0.0:6379\n").is_empty());
        assert!(refused_files("open /data/a.log: no such file or directory\n").is_empty());
        let script = zero_tail_script(&["appendonly.aof.1.incr.aof".into()]);
        assert!(
            script.starts_with("for n in 'appendonly.aof.1.incr.aof'; do find /data -xdev"),
            "{script}"
        );
        let d = |log: &str, out: &str, conv: Conv| {
            let ev = |what: &str, text: &str| Evidence {
                what: what.into(),
                source: String::new(),
                text: text.into(),
                bytes: text.len() as u64,
                truncated: false,
                status: Some(0),
            };
            let mut d = Diagnosis {
                summary: format!(
                    "redis exited while it started {}, before its readiness check passed (exit status 1)",
                    conv_words(conv)
                ),
                failure: "service-exited".into(),
                service: Some("redis".into()),
                evidence: vec![
                    ev("the log of redis", log),
                    ev(&format!("{REFUSED_END}redis"), out),
                ],
                ..Default::default()
            };
            refine(&mut d);
            d
        };
        let out = "11945 2048 /data/vol/redis-data/appendonlydir/appendonly.aof.1.incr.aof\n";
        let got = d(redis, out, Conv::Recovery);
        assert!(
            got.summary.ends_with(
                "; /data/vol/redis-data/appendonlydir/appendonly.aof.1.incr.aof ends in 2048 zero \
                 bytes, which ext4 leaves after a power cut on real hardware too (the first likely \
                 cause)"
            ),
            "{}",
            got.summary
        );
        let l = &got.likely[0];
        assert!(
            l.starts_with("redis refused /data/vol/redis-data/appendonlydir/appendonly.aof.1.incr.aof in the recovery boot after the power cut, and the file ends in 2048 zero bytes (11945 bytes in all)")
                && l.contains("redis/redis#5177")
                && l.contains("The verdict stands")
                && l.contains("data.mount: \"rw,data=journal\"")
                && l.contains("aof-load-truncated accepts only a file that ends early"),
            "{l}"
        );
        // a file without zeros at its end, the first boot, or no such file: nothing is said
        assert!(d(
            redis,
            "11945 0 /data/x/appendonly.aof.1.incr.aof\n",
            Conv::Recovery
        )
        .likely
        .is_empty());
        assert!(d(redis, out, Conv::Boot).likely.is_empty());
        assert!(d(redis, "", Conv::Recovery).likely.is_empty());
        // a whole block of zeros, and another program's words
        let got = d(
            "FATAL: corrupt record at the end of wal.log\n",
            "8192 4096 /data/db/wal.log\n",
            Conv::Recovery,
        );
        assert!(
            got.likely[0].contains("ends in at least 4,096 zero bytes"),
            "{:?}",
            got.likely
        );
        assert!(!got.likely[0].contains("aof-load-truncated"));
    }

    /// Milestone 452 (tentative number): the KVM engine's lines about a crawling guest clock,
    /// the SPIN's before the note's, without the engine's prefix.
    #[test]
    fn the_crawl_line_of_the_kvm_engine() {
        let dir = std::env::temp_dir().join(format!("hydo-diag-crawl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(crawl_line(&dir), None);
        std::fs::write(
            dir.join("one.engine.err"),
            "hydo-kvm boot: x\nhydo-kvm: a crawling clock: the guest's clock moved 7.5 ms\n",
        )
        .unwrap();
        assert_eq!(
            crawl_line(&dir).as_deref(),
            Some("a crawling clock: the guest's clock moved 7.5 ms")
        );
        std::fs::write(
            dir.join("engine.log"),
            "hydo-kvm: SPIN: the guest's clock moved 70.0 ms in 300 s\nRESULT one\n",
        )
        .unwrap();
        assert_eq!(
            crawl_line(&dir).as_deref(),
            Some("SPIN: the guest's clock moved 70.0 ms in 300 s")
        );
        // Milestone 469 (tentative number): the Mac engine's lines
        std::fs::write(
            dir.join("engine.log"),
            "hvm: x\nhydo-hvm: SPIN: the guest's clock moved 1.0 ms in 300 s\n",
        )
        .unwrap();
        assert_eq!(
            crawl_line(&dir).as_deref(),
            Some("SPIN: the guest's clock moved 1.0 ms in 300 s")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 466: the diagnosis's line about each vCPU where the engine ended the run.
    #[test]
    fn the_stacks_line_names_each_vcpu_and_the_runnable_threads() {
        use hydo_results::{Inspect, InspectStacks, RunPoint, StackThread, StackVcpu};
        let dir = std::env::temp_dir().join(format!("hydo-diag-stacks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(stacks_line(&dir), None);
        let v = |vcpu: u64, tid: u64, f: &str| StackVcpu {
            vcpu,
            pid: 300,
            tid,
            comm: "mysqld".into(),
            mode: "user".into(),
            pc: "0x1".into(),
            function: Some(f.into()),
        };
        let doc = Inspect {
            op: "stacks".into(),
            at: Some(RunPoint {
                point: "boot:812".into(),
                conversation: "boot".into(),
                stop: 812,
                at: None,
            }),
            stacks: Some(InspectStacks {
                vcpus: vec![
                    v(0, 301, "IB_thread::start"),
                    v(1, 305, "Detached_thread::run"),
                ],
                threads: vec![StackThread {
                    pid: 300,
                    tid: 306,
                    comm: "ib_log_writer".into(),
                    state: "running".into(),
                    runnable: true,
                    ..StackThread::default()
                }],
                ..InspectStacks::default()
            }),
            ..Inspect::default()
        };
        std::fs::write(
            dir.join(hydo_control::resources::STACKS_AT_END),
            serde_json::to_string(&doc).unwrap(),
        )
        .unwrap();
        assert_eq!(
            stacks_line(&dir).unwrap(),
            "where the engine ended the run (stop boot:812): vCPU 0 ran mysqld (pid 300, tid 301) \
             in user mode in IB_thread::start; vCPU 1 ran mysqld (pid 300, tid 305) in user mode \
             in Detached_thread::run; runnable and waiting for a vCPU: ib_log_writer (tid 306)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_service_log_goes_to_the_run_directory_and_the_summary_quotes_whole_lines() {
        assert_eq!(
            strip_ansi("\u{1b}[2m2026\u{1b}[0m \u{1b}[31mERROR\u{1b}[0m x\u{1b}]0;t\u{7}y"),
            "2026 ERROR xy"
        );
        let dir = std::env::temp_dir().join(format!("hydo-keep-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // a tail read: the first line starts in the middle; the last line is long
        let long = format!("\u{1b}[31mnode: store full: {}\u{1b}[0m", "x".repeat(510));
        let mut body = String::from("ing the repl\n");
        for i in 0..200 {
            body.push_str(&format!("line {i} of the start\n"));
        }
        body.push_str("opening the replica\n");
        body.push_str(&long);
        body.push('\n');
        let mut e = Evidence {
            what: "the log of node0".into(),
            source: "/tmp/hydo/node0.log".into(),
            text: body.clone(),
            bytes: 100_000,
            truncated: true,
            status: None,
        };
        keep_log(&dir, "node0", &mut e);
        let file = std::fs::read_to_string(dir.join("logs/node0.log")).unwrap();
        assert!(file.starts_with("line 0 of the start\n"), "{}", &file[..40]);
        assert!(!file.contains('\u{1b}'));
        assert!(file.ends_with(&format!("store full: {}\n", "x".repeat(510))));
        assert!(e.truncated && e.text.len() <= TAIL as usize);
        assert!(e.text.starts_with("line "), "{}", &e.text[..20]);
        // whole lines from the end while they fit into 600 characters
        let q = last_lines(&e.text);
        assert_eq!(q.len(), 4, "{q:?}");
        assert_eq!(q[0], "line 198 of the start");
        assert_eq!(q[2], "opening the replica");
        assert!(q[3].ends_with(&"x".repeat(510)));
        // one line longer than that is quoted whole
        let one = format!("a\n{}\n", "y".repeat(900));
        assert_eq!(last_lines(&one), ["y".repeat(900)]);
        // short lines: the last five
        let q = last_lines("a\nb\n\nc\nd\ne\nf\ng\n");
        assert_eq!(q, ["c", "d", "e", "f", "g"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 509 (tentative number): a failed provisioning quotes its failed command.
    #[test]
    fn a_failed_provisioning_quotes_its_failed_command() {
        let ev = |what: &str, text: &str| Evidence {
            what: what.into(),
            source: "/tmp/hydo/compose/log.f1".into(),
            text: text.into(),
            bytes: text.len() as u64,
            truncated: false,
            status: None,
        };
        let mut d = Diagnosis {
            summary: "the provisioning command failed (exit status 1)".into(),
            failure: "provision".into(),
            evidence: vec![
                ev("the log of app", "Started\n"),
                ev(
                    "the output of the command first_setup",
                    "UPDATE 0\nupdate template: 401 {\"error\":\"Not authenticated\"}\n",
                ),
            ],
            ..Default::default()
        };
        refine(&mut d);
        assert_eq!(
            d.summary,
            "the provisioning command failed (exit status 1); the command first_setup ends: UPDATE 0 | update template: 401 {\"error\":\"Not authenticated\"} (the whole output: logs/command.first_setup.log in the run directory)"
        );
        // a command without output adds nothing
        let mut d2 = Diagnosis {
            summary: "the provisioning command failed (exit status 1)".into(),
            failure: "provision".into(),
            evidence: vec![ev("the output of the command first_setup", "\n")],
            ..Default::default()
        };
        refine(&mut d2);
        assert_eq!(
            d2.summary,
            "the provisioning command failed (exit status 1)"
        );
    }

    /// Milestone 509 (tentative number): a failed setup command is quoted from its output, which
    /// the run directory keeps beside the service's empty log.
    #[test]
    fn a_failed_setup_command_is_quoted_from_its_output() {
        let ev = |what: &str, text: &str| Evidence {
            what: what.into(),
            source: "/tmp/hydo/x".into(),
            text: text.into(),
            bytes: text.len() as u64,
            truncated: false,
            status: None,
        };
        let mut d = Diagnosis {
            summary: "the setup command of api failed while it started (exit status 1)".into(),
            failure: "service-setup".into(),
            service: Some("api".into()),
            evidence: vec![
                ev("the log of api", ""),
                ev(
                    "the setup log of api",
                    "Traceback (most recent call last):\n  File \"m.py\", line 3\nFileNotFoundError: [Errno 2] No such file or directory: '/tmp/metrics/c.db'\n",
                ),
            ],
            ..Default::default()
        };
        refine(&mut d);
        assert!(
            d.summary.ends_with(
                "; its setup command's output ends: Traceback (most recent call last): | File \"m.py\", line 3 | FileNotFoundError: [Errno 2] No such file or directory: '/tmp/metrics/c.db' (the whole log: logs/api.setup.log in the run directory)"
            ),
            "{}",
            d.summary
        );
        // the output is kept beside the service's log
        let dir = std::env::temp_dir().join(format!("hydo-keep-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut e = d.evidence[1].clone();
        keep_log(&dir, "api.setup", &mut e);
        let kept = kept_logs(&dir);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0, "api.setup");
        let _ = std::fs::remove_dir_all(&dir);
        // without output of its own, the service's log is quoted as before
        let mut d2 = Diagnosis {
            summary: "the setup command of api failed while it started (exit status 1)".into(),
            failure: "service-setup".into(),
            service: Some("api".into()),
            evidence: vec![ev("the log of api", "listening\nfatal: no config\n")],
            ..Default::default()
        };
        refine(&mut d2);
        assert!(
            d2.summary.contains(
                "; its log ends: listening | fatal: no config (the whole log: logs/api.log"
            ),
            "{}",
            d2.summary
        );
    }

    /// Milestone 558 (tentative number): a start script whose `service apache2 start` handed over
    /// to systemctl, which ignored the start: the hazard quotes both lines and names
    /// `pid_namespace: true`.
    #[test]
    fn systemctl_in_a_chroot_names_the_pid_namespace() {
        let qlo = "Starting MySQL\n * Starting Apache httpd web server apache2\nInvoking 'systemctl start apache2'.\nUse 'systemctl status apache2' for more info.\nRunning in chroot, ignoring command 'start'\n *\n * The apache2 instance did not start within 20 seconds.\n";
        let why = known_hazard(qlo).unwrap();
        assert!(
            why.contains("`Running in chroot, ignoring command 'start'`"),
            "{why}"
        );
        assert!(
            why.contains("`Invoking 'systemctl start apache2'.`, then"),
            "{why}"
        );
        assert!(why.contains("`pid_namespace: true`"), "{why}");
        // without the line before it, the hazard quotes the one line
        let why = known_hazard("Running in chroot, ignoring command 'restart'\n").unwrap();
        assert!(why.contains("started nothing: `Running in chroot"), "{why}");
        assert_eq!(chroot_hazard("apache2 started\n"), None);
    }

    /// Milestone 558 (tentative number): the lines a check printed before the line the verdict
    /// quotes, without a tool's warnings, from the run's process ends or the check's kept output.
    #[test]
    fn a_checks_earlier_lines_join_the_verdict() {
        let out = "mysql: [Warning] Using a password on the command line interface can be insecure.\nmysql: [Warning] Using a password on the command line interface can be insecure.\n120 bookings of room type 1 (5 rooms)\na room is booked twice for the same night: room 1 on 2027-03-01: orders 4,5,1,3,2\na night holds more bookings than rooms: 2027-03-01: 6 bookings (0 back orders);2027-03-02: 6 bookings\n";
        let p = ProcessEnd {
            handle: "command 195".into(),
            command: Some("'/hydo/checks/final_rooms'".into()),
            status: 1,
            output: Some(out.into()),
            ..ProcessEnd::default()
        };
        let none = Path::new("/nonexistent-m558");
        // the verdict's text is cut at its end
        let core = "VIOLATION [rooms] a night holds more bookings than rooms: 2027-03-01: 6 bookings (0 ba";
        let w = check_before(std::slice::from_ref(&p), none, core);
        assert_eq!(
            w,
            " (before that line the check printed `120 bookings of room type 1 (5 rooms)` | `a room is booked twice for the same night: room 1 on 2027-03-01: orders 4,5,1,3,2`)"
        );
        // a check that printed only its verdict's line, another verdict, and an ERROR
        let one = ProcessEnd {
            output: Some("lost: k1, k2\n".into()),
            ..p.clone()
        };
        assert_eq!(
            check_before(&[one], none, "VIOLATION [keys] lost: k1, k2"),
            ""
        );
        assert_eq!(
            check_before(
                std::slice::from_ref(&p),
                none,
                "VIOLATION [x] other words here"
            ),
            ""
        );
        assert_eq!(
            check_before(std::slice::from_ref(&p), none, "ERROR service start (qlo)"),
            ""
        );
        // the kept output of the check, and long lines cut
        let dir = std::env::temp_dir().join(format!("m558-check-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("commands")).unwrap();
        let long = "x".repeat(300);
        std::fs::write(
            dir.join("commands/check-final_polls.log"),
            format!("20 polls, 59 user votes acknowledged twice\n{long}\na\nb\nc\na single-choice poll counts more votes than voters: p1: 8 votes from 4 users\n"),
        )
        .unwrap();
        let w = check_before(
            &[],
            &dir,
            "VIOLATION [polls] a single-choice poll counts more votes than voters: p1: 8 votes",
        );
        assert!(w.starts_with(" (before that line the check printed `20 polls, 59 user votes acknowledged twice` | `xxx"), "{w}");
        assert!(w.contains("x...` | `a` and 2 more lines)"), "{w}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            check_noise("WARNING: no TTY")
                && check_noise("psql: warning: x")
                && !check_noise("lost keys: k1")
        );
    }

    /// Milestone 428: a log that names a known limit of the guest puts it first among the likely
    /// causes, once, and a log without one changes nothing.
    #[test]
    fn known_hazards_in_a_log_are_named() {
        let fips = "starting\nAWS-LC FIPS failure caused by:\nCPU Jitter entropy RNG initialization failed\n";
        let parent = "  File \"/lifecycle/gunicorn.conf.py\", line 61, in when_ready\n    os.kill(os.getppid(), SIGUSR1)\nPermissionError: [Errno 1] Operation not permitted\n";
        assert!(known_hazard(fips).unwrap().contains("FIPS mode"));
        assert!(
            known_hazard("panic: fips140/drbg: failed to obtain initial entropy")
                .unwrap()
                .contains("GODEBUG")
        );
        assert!(known_hazard(parent).unwrap().contains("own_parent: true"));
        // Milestone 443 (tentative number): s6-overlay's /init outside a PID namespace
        assert!(
            known_hazard("s6-overlay-suexec: fatal: can only run as pid 1")
                .unwrap()
                .contains("pid_namespace: true")
        );
        assert_eq!(known_hazard("Operation not permitted"), None);
        // Milestone 519 (tentative number): TCMalloc without room for its regions (mongo:8.0 on
        // the Mac engine's kernels with 39 bits of virtual address)
        let mongo = "{\"t\":{\"$date\":\"2026-12-22T00:00:01.000+00:00\"},\"s\":\"I\"}\n121 src/third_party/tcmalloc/dist/tcmalloc/system-alloc.cc:755] MmapAligned() failed - unable to allocate with tag (hint=0xcc940000000, size=1073741824, alignment=1073741824) - is something limiting address placement?\n";
        let why = known_hazard(mongo).unwrap();
        assert!(why.contains("TCMalloc") && why.contains("39 bits"), "{why}");
        assert!(why.contains("fingerprint epoch 10"), "{why}");
        assert!(
            why.contains("mongo:7.0") || why.contains("build the image again"),
            "{why}"
        );
        // Milestone 482 (tentative number): a lookup of the guest's own host name
        let kafka = "[2026-12-19 10:00:00,000] ERROR Exiting Kafka due to fatal exception (kafka.Kafka$)\njava.net.UnknownHostException: hvm: hvm: Try again\n\tat java.base/java.net.InetAddress.getLocalHost(InetAddress.java:1915)";
        let why = known_hazard(kafka).unwrap();
        assert!(why.contains("own host name `hvm`"), "{why}");
        assert!(why.contains("127.0.1.1 hvm (none)") && why.contains("guest.hosts_own_name"));
        for (line, name) in [
            (
                "java.net.UnknownHostException: (none): (none): Name or service not known",
                "(none)",
            ),
            (
                "sudo: unable to resolve host (none): Name or service not known",
                "(none)",
            ),
            (
                "ERROR: epmd error for host hvm: nxdomain (non-existing domain)",
                "hvm",
            ),
            ("getaddrinfo(hvm): Name does not resolve", "hvm"),
            ("Error: getaddrinfo ENOTFOUND hvm", "hvm"),
            ("lookup (none): no such host", "(none)"),
        ] {
            let why = own_name_hazard(line).unwrap_or_else(|| panic!("{line}"));
            assert!(why.contains(&format!("`{name}`")), "{line}: {why}");
        }
        // another name, or the own name without a failed lookup, is not this hazard
        assert_eq!(
            own_name_hazard("java.net.UnknownHostException: kafka-1"),
            None
        );
        assert_eq!(own_name_hazard("lookup hvmx: no such host"), None);
        assert_eq!(own_name_hazard("booted on hvm (none)"), None);
        // Milestone 434: Rocket.Chat's air-gapped restriction, in hydo-drive's trial write
        let rc = "hydo-drive: r0: write POST /api/v1/chat.sendMessage answered 400: {\"success\":false,\"error\":\"restricted-workspace\"}";
        assert!(known_hazard(rc)
            .unwrap()
            .contains("mount it over the image's file with mounts:"));
        let mut d = Diagnosis {
            summary: "server exited".into(),
            likely: vec!["something else".into()],
            ..Default::default()
        };
        let logs = [("server", fips), ("worker", parent), ("db", "ready\n")];
        add_hazards(&mut d, logs.iter().copied());
        add_hazards(&mut d, logs.iter().copied());
        assert_eq!(d.likely.len(), 3, "{:?}", d.likely);
        assert!(d.likely[0].starts_with("server: its crypto library runs in FIPS mode"));
        assert!(d.likely[1].starts_with("worker: the program sends its parent a signal"));
        assert!(
            d.summary.contains("; server: its crypto library"),
            "{}",
            d.summary
        );
    }

    #[test]
    fn a_sigkill_hydo_did_not_send_points_at_memory() {
        let p = ProcessEnd {
            handle: "provision".into(),
            status: 137,
            signal: Some(9),
            signal_by_hydo: Some(false),
            ..ProcessEnd::default()
        };
        assert!(likely_of(&p, &g(256, "hvx", "v2"))
            .unwrap()
            .contains("out-of-memory killer"));
        let mut k = p.clone();
        k.signal_by_hydo = Some(true);
        assert_eq!(likely_of(&k, &g(256, "hvx", "v2")), None);
        let nf = ProcessEnd {
            handle: "s".into(),
            status: 127,
            ..ProcessEnd::default()
        };
        assert!(likely_of(&nf, &g(1024, "hvx", "v2"))
            .unwrap()
            .contains("not found"));
    }

    fn g(ram: u64, backend: &str, cpu: &str) -> Guest {
        Guest {
            ram,
            backend: backend.into(),
            cpu: cpu.into(),
        }
    }

    /// Milestone 422: SIGILL names the guest's CPU (ScyllaDB 2026.4.0, built for x86-64-v3, on
    /// the default CPU), and a program's own CPU check names the feature the level lacks
    /// (ScyllaDB at `guest.cpu: v3`).
    #[test]
    fn sigill_and_a_cpu_check_name_the_guest_cpu() {
        let ill = ProcessEnd {
            handle: "scylla1".into(),
            status: 132,
            signal: Some(4),
            ..ProcessEnd::default()
        };
        let v2 = likely_of(&ill, &g(4096, "hvx", "v2")).unwrap();
        assert!(
            v2.contains("SIGILL") && v2.contains("Set `guest.cpu: v3`"),
            "{v2}"
        );
        let v3 = likely_of(&ill, &g(4096, "kvm", "v3")).unwrap();
        assert!(
            v3.contains("PCLMULQDQ") && v3.contains("open item 223"),
            "{v3}"
        );
        assert!(!v3.contains("Set `guest.cpu: v3`"), "{v3}");
        let mac = likely_of(&ill, &g(1024, "hvm", "v2")).unwrap();
        assert!(mac.contains("arm64"), "{mac}");
        // the check's message: PCLMUL is missing at every level; SSE 4.2 is not
        let check = ProcessEnd {
            handle: "scylla1".into(),
            status: 1,
            output: Some(
                "ERROR 2026-11-30 main - Scylla requires a processor with SSE 4.2 and PCLMUL \
                 support"
                    .into(),
            ),
            ..ProcessEnd::default()
        };
        let c = likely_of(&check, &g(4096, "hvx", "v3")).unwrap();
        assert!(c.starts_with("scylla1 stopped at a CPU check"), "{c}");
        assert!(
            c.contains("names PCLMULQDQ,") && c.contains("on hvx lacks"),
            "{c}"
        );
        assert!(!c.contains("SSE4.2"), "{c}");
        // AVX2 at v2: v3 has it
        let avx = ProcessEnd {
            output: Some("this CPU does not support AVX2".into()),
            ..check.clone()
        };
        let a = likely_of(&avx, &g(4096, "hvx", "v2")).unwrap();
        assert!(a.contains("set `guest.cpu: v3`"), "{a}");
        assert_eq!(likely_of(&avx, &g(4096, "hvx", "v3")), None);
        // a word inside another, or output that does not speak of the CPU
        assert_eq!(cpu_features("AVX2 only"), [("AVX2", Some("v3"))]);
        assert!(cpu_features("PAES WAES BMIx").is_empty());
        let key = ProcessEnd {
            output: Some("could not load the AES key".into()),
            ..check
        };
        assert_eq!(likely_of(&key, &g(4096, "hvx", "v3")), None);
    }
}

/// The recorded runs of `tests/fixtures/inspect/` (real hvx runs of the Redis example and broken
/// copies of it): what the host layer and the timeline say, and that reading never writes.
#[cfg(test)]
mod fixtures {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/inspect")
            .join(name)
    }

    /// Every file's bytes, by name.
    fn files(d: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        v.sort();
        v
    }

    /// Milestone 355: after one service's power loss (`L=`) whose restart failed, the diagnosis
    /// names the service and quotes its log, as after a whole-guest cut. Before, the verdict's
    /// `(after its power loss)` hid the service, and the line quoted nothing.
    #[test]
    fn a_failed_restart_after_a_power_loss_quotes_the_service_log() {
        let dir = std::env::temp_dir().join(format!("hydo-diag-lossy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in files(&fixture("badconf")) {
            let bytes = match String::from_utf8(bytes) {
                Ok(text) => text
                    .replace(
                        "ERROR service start (redis)",
                        "ERROR redis restart failed (after its power loss)",
                    )
                    .into_bytes(),
                Err(e) => e.into_bytes(),
            };
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let rec = Recorded::load(&dir).unwrap();
        let mut g = host(&rec).unwrap();
        assert_eq!(g.service.as_deref(), Some("redis"), "{}", g.summary);
        assert_eq!(g.failure, "service-exited");
        assert!(
            g.summary
                .starts_with("redis exited while it was restarted after its power loss"),
            "{}",
            g.summary
        );
        // the evidence reads the named service's log first, and the summary quotes its end
        let log = "Failed to open the database: Corruption: Sst file size mismatch\n";
        g.evidence.push(Evidence {
            what: "the log of redis".into(),
            source: "/tmp/hydo/redis.log".into(),
            text: log.into(),
            bytes: log.len() as u64,
            truncated: false,
            status: None,
        });
        refine(&mut g);
        assert!(
            g.summary.contains(
                "; its log ends: Failed to open the database: Corruption: Sst file size mismatch"
            ),
            "{}",
            g.summary
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy of a fixture in a folder of its own, with `edit` applied to each text file.
    fn copy_of(name: &str, tag: &str, edit: impl Fn(&str, String) -> String) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hydo-diag-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, bytes) in files(&fixture(name)) {
            let bytes = match String::from_utf8(bytes) {
                Ok(t) => edit(&n, t).into_bytes(),
                Err(e) => e.into_bytes(),
            };
            std::fs::write(dir.join(n), bytes).unwrap();
        }
        dir
    }

    /// Milestone 463 (tentative number): a failed start whose run kept the agent's events and the
    /// service's log is diagnosed from them, without a replay, and says the same as the replay
    /// did (the fixture's `result.json` holds the replay's diagnosis). Without the events or the
    /// log, or for a failure that only the guest can explain, the reason for the replay is named.
    #[test]
    fn a_failed_start_is_diagnosed_from_what_the_run_kept() {
        let log = "[hydo: the first 9 bytes of the log left out]\n\n*** FATAL CONFIG FILE ERROR (Redis 7.2.4) ***\nReading the configuration file, at line 10\n>>> 'appendfsync \"sometimes\"'\nargument(s) must be one of the following: everysec, always, no\n";
        let dir = copy_of("badconf", "kept", |_, t| t);
        std::fs::create_dir_all(dir.join(LOGS_DIR)).unwrap();
        std::fs::write(dir.join(LOGS_DIR).join("redis.log"), log).unwrap();
        let rec = Recorded::load(&dir).unwrap();
        let mut d = host(&rec).unwrap();
        let kept = kept_logs(&dir);
        assert_eq!(replay_reason(&rec, &d, &kept), None);
        from_kept(&rec, &mut d, &kept);
        assert_eq!(d.evidence_status, "kept");
        assert_eq!(d.evidence[0].what, "the log of redis");
        assert_eq!(d.evidence[0].source, "logs/redis.log");
        assert!(d.evidence[0].truncated);
        assert!(
            !d.evidence[0].text.contains("[hydo:"),
            "{}",
            d.evidence[0].text
        );
        // the replay's evidence of the same log (the fixture's) gives the same conclusions
        let mut r = host(&rec).unwrap();
        let mut e = rec.doc.diagnosis.as_ref().unwrap().evidence[0].clone();
        assert_eq!(e.what, "the log of redis");
        e.text = evidence_tail(&e.text).0;
        r.evidence.push(e);
        refine(&mut r);
        assert_eq!(d.summary, r.summary);
        assert_eq!(d.likely, r.likely);
        assert!(d.summary.contains("its log ends: "), "{}", d.summary);
        // the kept log is not written again
        assert_eq!(
            std::fs::read_to_string(dir.join(LOGS_DIR).join("redis.log")).unwrap(),
            log
        );
        // no log of the failed service: the replay reads it
        std::fs::remove_dir_all(dir.join(LOGS_DIR)).unwrap();
        let kept = kept_logs(&dir);
        assert_eq!(
            replay_reason(&rec, &d, &kept).as_deref(),
            Some("the run kept no log of redis")
        );
        // ... unless the run read every service's log after its verdict: then it was empty
        let read = "{\"at\":828915,\"by\":\"main\",\"bytes\":\"{\\\"id\\\":12,\\\"max\\\":16384,\\\"op\\\":\\\"read\\\",\\\"path\\\":\\\"/tmp/hydo/redis.log\\\",\\\"v\\\":1}\\n\",\"id\":12,\"n\":22257,\"t\":\"send\"}\n";
        let read_dir = copy_of("badconf", "read", |n, t| {
            if n != "control.boot.jsonl" {
                return t;
            }
            let at = t.find("{\"end\":").unwrap();
            format!("{}{read}{}", &t[..at], &t[at..])
        });
        let rec2 = Recorded::load(&read_dir).unwrap();
        assert!(logs_read_after_verdict(&rec2));
        assert!(!logs_read_after_verdict(&rec));
        assert_eq!(replay_reason(&rec2, &host(&rec2).unwrap(), &[]), None);
        // a failure that only the guest explains
        let mut nr = host(&rec).unwrap();
        nr.failure = "service-not-ready".into();
        let kept = vec![("redis".to_string(), "x\n".to_string())];
        assert_eq!(
            replay_reason(&rec, &nr, &kept).as_deref(),
            Some("only the guest can run the readiness check of redis once")
        );
        // no agent events (hvx's console has none): the replay reads them
        std::fs::remove_file(dir.join(super::super::timeline::AGENT_EVENTS)).unwrap();
        let rec3 = Recorded::load(&dir).unwrap();
        assert!(replay_reason(&rec3, &host(&rec3).unwrap(), &kept)
            .unwrap()
            .starts_with("the run kept no agent events"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&read_dir);
    }

    #[test]
    fn a_service_that_exits_at_start_is_named_with_its_status() {
        let d = fixture("badconf");
        let before = files(&d);
        let rec = Recorded::load(&d).unwrap();
        let g = host(&rec).unwrap();
        assert_eq!(g.failure, "service-exited");
        assert_eq!(g.service.as_deref(), Some("redis"));
        let p = g.process.as_ref().unwrap();
        assert_eq!((p.handle.as_str(), p.status, p.signal), ("redis", 1, None));
        assert_eq!(g.probe.as_ref().unwrap().why, "died");
        assert_eq!(g.verdict_at.as_ref().unwrap().point, "boot:22257");
        // the timeline has the exit at its stop, from the replayed agent events (hvx)
        let ev = super::super::timeline::events(&rec);
        let exit = ev.iter().find(|e| e.kind == "exit").unwrap();
        assert_eq!(exit.point.as_deref(), Some("boot:22247"));
        assert_eq!(exit.service.as_deref(), Some("redis"));
        assert_eq!(files(&d), before, "inspecting changed the recorded run");
    }

    #[test]
    fn a_sigkill_nobody_sent_in_provisioning() {
        let d = fixture("oom");
        let before = files(&d);
        let rec = Recorded::load(&d).unwrap();
        let g = host(&rec).unwrap();
        assert_eq!(g.failure, "provision");
        let p = g.process.as_ref().unwrap();
        assert_eq!(
            (p.signal_name.as_deref(), p.signal_by_hydo),
            (Some("KILL"), Some(false))
        );
        assert!(
            g.likely[0].contains("out-of-memory killer"),
            "{:?}",
            g.likely
        );
        assert_eq!(files(&d), before);
    }

    /// Milestone 374: a SIGKILL that hydo sent from the guest (a `kill-now-<svc>` reaction's relay,
    /// which leaves the note `KILLED <svc> ...`) is hydo's, not the out-of-memory killer's (Garnet,
    /// open item 192).
    #[test]
    fn a_sigkill_of_a_reaction_relay_is_hydos() {
        let dir = std::env::temp_dir().join(format!("hydo-diag-relay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in files(&fixture("oom")) {
            let bytes = if name == "control.boot.jsonl" {
                let text = String::from_utf8(bytes).unwrap();
                let note = "{\"by\":\"main\",\"line\":\"hydo-ob: KILLED provision at the event (reaction A=x.y:kill-now-provision, 1 processes)\",\"n\":23329,\"t\":\"note\"}\n";
                let at = text
                    .find("{\"by\":\"main\",\"line\":\"HYDO-ORACLE")
                    .unwrap();
                format!("{}{note}{}", &text[..at], &text[at..]).into_bytes()
            } else {
                bytes
            };
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let rec = Recorded::load(&dir).unwrap();
        let g = host(&rec).unwrap();
        let p = g.process.as_ref().unwrap();
        assert_eq!(
            (p.signal_name.as_deref(), p.signal_by_hydo),
            (Some("KILL"), Some(true))
        );
        assert!(
            !g.likely.iter().any(|l| l.contains("out-of-memory killer")),
            "{:?}",
            g.likely
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_power_cut_run_has_three_conversations_and_its_points() {
        use super::super::drive::Target;
        use super::super::{target_of, timeline};
        let d = fixture("cut");
        let before = files(&d);
        let rec = Recorded::load(&d).unwrap();
        let g = host(&rec).unwrap();
        assert_eq!(g.failure, "violation");
        let end = rec.end().unwrap();
        assert_eq!(end.conv, Conv::Recovery);
        // snapshots: the workload yes, the recovery boot no
        let before_cut = Target {
            conv: Conv::Run,
            stop: 23170,
        };
        assert!(rec.snapshot_ok(before_cut).is_ok());
        assert!(rec.snapshot_ok(end).is_err());
        assert_eq!(target_of(&rec, "run:23170").unwrap(), before_cut);
        assert_eq!(target_of(&rec, "end").unwrap(), end);
        for bad in ["run:1", "nowhere:3", "run:x", "recovery:99999999"] {
            let p = target_of(&rec, bad).unwrap_err();
            assert_eq!(p.code, "bad-point", "{bad}");
            assert!(!p.try_.is_empty(), "{bad}");
        }
        let ev = timeline::events(&rec);
        let cut = ev.iter().find(|e| e.kind == "fault").unwrap();
        assert_eq!(cut.point.as_deref(), Some("run:23170"));
        assert_eq!(cut.service, None, "POWER CUT names no service");
        // the documents are results documents, paged
        let dir = d.display().to_string();
        let doc = timeline::cmd(&[dir.clone(), "--kind".into(), "fault,verdict".into()]).unwrap();
        match hydo_results::reader::document(&doc.to_string()).unwrap() {
            hydo_results::reader::Record::Timeline(t) => {
                assert!(t
                    .events
                    .iter()
                    .all(|e| e.kind == "fault" || e.kind == "verdict"));
                assert!(!t.truncated);
            }
            r => panic!("{r:?}"),
        }
        let page = timeline::cmd(&[dir, "--limit".into(), "2".into()]).unwrap();
        assert_eq!(page["truncated"], true);
        assert!(page["next"].as_str().unwrap().contains("--offset 2"));
        assert_eq!(files(&d), before);
        // hvx: no agent line in the consoles, so the host layer cannot claim no process failed
        assert!(
            g.summary.contains("--evidence") && !g.summary.contains("No service exited"),
            "{}",
            g.summary
        );
    }

    /// The power-cut run with the agent events a replay would keep (`agent-events.jsonl`), in a
    /// copy of the fixture.
    fn cut_with_events(name: &str, events: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hydo-diagnose-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for e in std::fs::read_dir(fixture("cut")).unwrap().flatten() {
            std::fs::copy(e.path(), d.join(e.file_name())).unwrap();
        }
        std::fs::write(d.join(super::super::timeline::AGENT_EVENTS), events).unwrap();
        d
    }

    /// Milestone 192: the recovery boot's start of a service fails (its process exits with
    /// status 2 and its readiness check sees it die): the host controller's verdict is
    /// `VIOLATION service cannot recover (committed data unrecoverable) (redis)`, and the
    /// diagnosis names redis, its exit and its readiness check instead of "No process failed".
    #[test]
    fn a_service_that_does_not_start_in_the_recovery_boot_is_named() {
        let d = cut_with_events(
            "nostart",
            concat!(
                r#"{"conversation":"recovery","stop":23300,"at":824500,"line":{"ev":"exit","h":"redis","id":12,"v":1,"status":2}}"#,
                "\n",
                r#"{"conversation":"recovery","stop":23306,"at":824608,"line":{"ev":"probe","id":13,"ok":false,"why":"died","status":1,"tries":1,"v":1}}"#,
                "\n"
            ),
        );
        let v =
            "HYDO-ORACLE: VIOLATION service cannot recover (committed data unrecoverable) (redis)";
        let p = d.join(hydo_results::RUN_DOC);
        let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        doc["verdict"]["text"] = Value::String(v.into());
        std::fs::write(&p, serde_json::to_string(&doc).unwrap()).unwrap();
        let rec = Recorded::load(&d).unwrap();
        let g = host(&rec).unwrap();
        assert_eq!(g.failure, "service-exited", "{}", g.summary);
        assert_eq!(g.service.as_deref(), Some("redis"));
        let pe = g.process.as_ref().unwrap();
        assert_eq!((pe.status, pe.signal), (2, None));
        assert_eq!(g.probe.as_ref().unwrap().why, "died");
        assert!(
            g.summary
                .contains("in the recovery boot after the power cut")
                && g.summary.contains("exit status 2"),
            "{}",
            g.summary
        );
        // without the replayed events (hvx), the summary says where to get them
        std::fs::remove_file(d.join(super::super::timeline::AGENT_EVENTS)).unwrap();
        let g2 = host(&Recorded::load(&d).unwrap()).unwrap();
        assert!(g2.summary.contains("--evidence"), "{}", g2.summary);
        let _ = std::fs::remove_dir_all(d);
    }

    /// Milestone 192: a service that exits by itself in the recovery boot is named, so that a
    /// "lost" verdict is not read as data loss (it said "No process failed" before).
    #[test]
    fn a_service_that_dies_in_the_recovery_boot_is_named() {
        // redis (spawned as command 12 in the recovery boot) passed its readiness check
        // (command 13), then exited with status 2 before the check (command 14) read it
        let d = cut_with_events(
            "died",
            concat!(
                r#"{"conversation":"recovery","stop":23999,"at":841857,"line":{"ev":"probe","id":13,"ok":true,"why":"ok","status":0,"tries":1,"v":1}}"#,
                "\n",
                r#"{"conversation":"recovery","stop":24019,"at":842175,"line":{"ev":"exit","h":"redis","id":12,"v":1,"status":2}}"#,
                "\n"
            ),
        );
        let rec = Recorded::load(&d).unwrap();
        let g = host(&rec).unwrap();
        assert_eq!(g.failure, "service-exited", "{}", g.summary);
        assert_eq!(g.service.as_deref(), Some("redis"));
        let p = g.process.as_ref().unwrap();
        assert_eq!((p.handle.as_str(), p.status, p.signal), ("redis", 2, None));
        assert_eq!(p.at.as_ref().unwrap().point, "recovery:24019");
        assert!(p.command.as_deref().unwrap().contains("redis-server"));
        assert!(
            g.summary.contains("in the recovery boot") && g.summary.contains("exit status 2"),
            "{}",
            g.summary
        );
        assert_eq!(g.probe, None, "its readiness check passed");
        // a readiness check that never passed in the recovery boot, and no exit
        let d2 = cut_with_events(
            "notready",
            concat!(
                r#"{"conversation":"recovery","stop":23999,"at":841857,"line":{"ev":"probe","id":13,"ok":false,"why":"deadline","status":1,"tries":120,"v":1}}"#,
                "\n"
            ),
        );
        let g2 = host(&Recorded::load(&d2).unwrap()).unwrap();
        assert_eq!(g2.failure, "service-not-ready", "{}", g2.summary);
        assert_eq!(g2.probe.as_ref().unwrap().why, "deadline");
        assert_eq!(g2.service.as_deref(), Some("redis"));
        // every service up: the old words, now saying what was checked
        let d3 = cut_with_events(
            "fine",
            concat!(
                r#"{"conversation":"recovery","stop":23999,"at":841857,"line":{"ev":"probe","id":13,"ok":true,"why":"ok","status":0,"tries":1,"v":1}}"#,
                "\n"
            ),
        );
        let g3 = host(&Recorded::load(&d3).unwrap()).unwrap();
        assert_eq!(g3.failure, "violation");
        assert!(g3.summary.contains("No service exited"), "{}", g3.summary);
        for x in [d, d2, d3] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    /// Milestone 556 (tentative number): a readiness check that went on in parts names the whole
    /// wait and its parts.
    #[test]
    fn a_check_in_parts_names_the_whole_wait() {
        assert_eq!(waits_words(&[60]), "");
        assert_eq!(
            waits_words(&[900, 60]),
            ", in checks of 900 s and 60 s one after the other"
        );
        assert_eq!(
            waits_words(&[900, 60, 60]),
            ", in checks of 900 s, 60 s and 60 s one after the other"
        );
    }

    /// Milestone 556 (tentative number): Pretix's log (bug campaign Z): the summary of a start
    /// that did not pass quotes the lines of the whole kept log that name the cause, once each,
    /// and a write to the read-only root names `writable: overlay`.
    #[test]
    fn the_cause_in_a_services_log_is_quoted() {
        let log = "2026-12-25 00:00:11,643 INFO spawned: 'nginx' with pid 468\n\
            2026/12/25 00:00:11 [emerg] 468#468: mkdir() \"/var/lib/nginx/body\" failed (30: Read-only file system)\n\
            2026-12-25 00:00:11,644 WARN exited: nginx (exit status 1; not expected)\n\
            [2026-12-25 00:00:11,648: INFO/MainProcess] celery@pretix ready.\n\
            2026/12/25 00:00:13 [emerg] 479#479: mkdir() \"/var/lib/nginx/body\" failed (30: Read-only file system)\n\
            2026-12-25 00:00:16,655 INFO gave up: nginx entered FATAL state, too many start retries too quickly\n";
        assert_eq!(
            cause_lines(log),
            [
                "2026/12/25 00:00:11 [emerg] 468#468: mkdir() \"/var/lib/nginx/body\" failed (30: Read-only file system)",
                "2026-12-25 00:00:16,655 INFO gave up: nginx entered FATAL state, too many start retries too quickly"
            ]
        );
        assert!(cause_lines("started\nlistening on 80\n").is_empty());
        let dir = std::env::temp_dir().join(format!("hydo-diag-cause-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(LOGS_DIR)).unwrap();
        // the log's start is in the kept file only: the evidence holds its last lines
        let long = format!("{log}{}", "[INFO] celery: a task line\n".repeat(200));
        std::fs::write(dir.join(LOGS_DIR).join("pretix.log"), &long).unwrap();
        let mut d = Diagnosis {
            summary: "pretix kept running but its readiness check `pxc ready` did not pass in 960 s (960 tries, last status 1), in checks of 900 s and 60 s one after the other".into(),
            failure: "service-not-ready".into(),
            service: Some("pretix".into()),
            evidence: vec![Evidence {
                what: "the log of pretix".into(),
                source: "/tmp/hydo/pretix.log".into(),
                text: "[INFO] celery: a task line\n".repeat(100),
                bytes: long.len() as u64,
                truncated: true,
                status: None,
            }],
            ..Default::default()
        };
        refine_at(&mut d, &dir);
        assert!(
            d.summary.contains("; its log names the cause: 2026/12/25 00:00:11 [emerg] 468#468: mkdir() \"/var/lib/nginx/body\" failed (30: Read-only file system) | 2026-12-25 00:00:16,655 INFO gave up: nginx entered FATAL state"),
            "{}",
            d.summary
        );
        assert!(
            d.summary.ends_with("; pretix wrote to its read-only root: give it `writable: overlay` in hydo/hydo.yaml"),
            "{}",
            d.summary
        );
        assert!(
            d.likely[0].starts_with(
                "pretix wrote to its image's read-only root (/var/lib/nginx/body): `2026/12/25"
            ),
            "{}",
            d.likely[0]
        );
        // KurrentDB's words for a full disk, 30 lines before the log's end
        let full = format!(
            "System.IO.IOException: Failed to create '/var/lib/eventstore/chunk-000000.000000.tmp' with allocation size '268439552' because the disk was full.\n{}",
            "[ 724, 6,00:01:09.098,INF] Service 'X' has shut down.\n".repeat(30)
        );
        std::fs::write(dir.join(LOGS_DIR).join("recovery-n1.log"), &full).unwrap();
        let mut k = Diagnosis {
            summary: "a check failed".into(),
            failure: "violation".into(),
            service: Some("n1".into()),
            verdict_at: Some(RunPoint {
                point: "recovery:9".into(),
                conversation: "recovery".into(),
                stop: 9,
                at: Some(1),
            }),
            ..Default::default()
        };
        refine_at(&mut k, &dir);
        assert!(
            k.likely[0].starts_with("n1: a file system that it writes is full"),
            "{:?}",
            k.likely
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
