//! Why `hydo onboard --auto`'s run without faults kept the guest busy until an engine's limit
//! ended it (Milestone 555, tentative number): a service in a loop, or a guest short of memory.
//!
//! Bug campaign Y's `--auto` on BullMQ ran its run without faults twice, 1,881 s and 2,138 s on a
//! KVM runner, and each ended `ERROR check: exit budget exhausted (the guest was busy)`. `--auto`
//! blamed guest memory and doubled `guest.ram_mib`. The run's own files said otherwise: both
//! workers had started before the API's migrations and logged one error again and again
//! (`schema "bullmq" is not initialized`), until each log held 660 MiB; no program ran out of
//! memory; and the check phase spent its exits on the serial port, reading a worker's log for the
//! error scan (`errors:`), 13 MiB of it when the budget ran out. [`read`] gathers that evidence
//! from a run's directory, and [`loop_advice`] names the loop when memory is not the cause.

use serde_json::Value;
use std::path::Path;

/// The host time that `--auto` gives each phase of its run without faults (`--run-limit`), the
/// limit that hvx's runs have by default. A failed run without faults ends after at most this
/// much host time in one phase, with the evidence below, instead of an engine's exit budget or
/// its limit of 7,200 s (KVM and the Mac).
pub const AUTO_RUN_LIMIT: u64 = 900;

/// The fewest times a line repeats before it counts as a loop ([`Loop`]).
const LOOP_MIN: usize = 20;

/// A service whose log repeats one line: most of its last lines are that line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loop {
    pub service: String,
    /// The line as the service wrote it last (at most 200 characters).
    pub line: String,
    /// How often the line came in the log's lines that the run kept.
    pub count: usize,
    /// The log's lines that the run kept.
    pub lines: usize,
    /// The log's size in bytes when the run read it (with what the run left out).
    pub bytes: u64,
}

/// The host's read of a service's log when the run ended: the error scan (`errors:`) reads each
/// log whole, so a log of hundreds of MiB keeps the guest busy on the serial port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub service: String,
    /// The bytes read so far.
    pub offset: u64,
}

/// What a failed run's directory says about loops and memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    pub loops: Vec<Loop>,
    pub reading: Option<Reading>,
    /// What says that the guest was short of memory, in words; None when nothing does.
    pub memory: Option<String>,
    /// The words of the checks of memory that found nothing (for the advice).
    pub memory_checked: Vec<String>,
}

/// A line with every run of digits as `#`, trimmed: lines that differ only in a time, a count
/// or an id are one line.
fn shape(l: &str) -> String {
    let mut s = String::new();
    let mut digit = false;
    for c in l.trim().chars().take(400) {
        if c.is_ascii_digit() {
            if !digit {
                s.push('#');
            }
            digit = true;
        } else {
            s.push(c);
            digit = false;
        }
    }
    s
}

/// The loop in one service's kept log `text` (`logs/<service>.log`), if one line makes at least
/// [`LOOP_MIN`] and half of its lines.
pub fn log_loop(service: &str, text: &str) -> Option<Loop> {
    let (omitted, body) = match text.split_once('\n') {
        Some((first, rest)) if first.starts_with("[hydo: the first ") => (
            first
                .trim_start_matches("[hydo: the first ")
                .split(' ')
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0),
            rest,
        ),
        _ => (0, text),
    };
    // Milestone 558 (tentative number): the runner's notes inside a log that kept its start
    let lines: Vec<&str> = body
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("[hydo: "))
        .collect();
    let mut counts: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    for (i, l) in lines.iter().enumerate() {
        let e = counts.entry(shape(l)).or_insert((0, i));
        e.0 += 1;
        e.1 = i;
    }
    let (_, &(count, last)) = counts.iter().max_by_key(|(_, (n, _))| *n)?;
    if count < LOOP_MIN || count * 2 < lines.len() {
        return None;
    }
    Some(Loop {
        service: service.to_string(),
        line: lines[last].trim().chars().take(200).collect(),
        count,
        lines: lines.len(),
        bytes: omitted + body.len() as u64,
    })
}

/// Kernel functions of a thread that reclaims memory or that the out-of-memory killer runs in.
const RECLAIM: &[&str] = &[
    "shrink_",
    "try_to_free_pages",
    "do_try_to_free_pages",
    "__alloc_pages_slowpath",
    "__perform_reclaim",
    "throttle_direct_reclaim",
    "balance_pgdat",
    "out_of_memory",
    "oom_kill",
];

/// The first thread of the stacks at the engine's end (`stacks-at-end.json`) that was reclaiming
/// memory: (its command, the function).
fn reclaiming(stacks: &Value) -> Option<(String, String)> {
    stacks["stacks"]["threads"]
        .as_array()?
        .iter()
        .find_map(|t| {
            let f = t["kernel"].as_array()?.iter().find_map(|f| {
                let name = f["function"].as_str()?;
                RECLAIM
                    .iter()
                    .any(|r| name.starts_with(r))
                    .then(|| name.to_string())
            })?;
            Some((t["comm"].as_str().unwrap_or("?").to_string(), f))
        })
}

/// The service and the offset of the last read of a service's log that the host sent in the
/// run's control transcript (`control.jsonl`), from its last 256 KiB.
fn last_log_read(dir: &Path, services: &[String]) -> Option<Reading> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(dir.join("control.jsonl")).ok()?;
    let len = f.metadata().ok()?.len();
    let from = len.saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    for l in text.lines().rev() {
        let Ok(rec) = serde_json::from_str::<Value>(l) else {
            continue;
        };
        if rec["t"].as_str() != Some("send") {
            continue;
        }
        let Ok(body) = serde_json::from_str::<Value>(rec["bytes"].as_str().unwrap_or("").trim())
        else {
            continue;
        };
        if body["op"].as_str() != Some("read") {
            return None;
        }
        let path = body["path"].as_str()?;
        let file = path.rsplit('/').next()?;
        let svc = file
            .strip_suffix(".log.old")
            .or_else(|| file.strip_suffix(".log"))?;
        if !services.iter().any(|s| s == svc) {
            return None;
        }
        return Some(Reading {
            service: svc.to_string(),
            offset: body["offset"].as_u64().unwrap_or(0),
        });
    }
    None
}

/// The evidence in a failed run's directory `dir` (`hydo run --out`): each service's kept log (`logs/`), the stacks at the engine's end, the kernel's messages
/// of its diagnosis, the services' memory in `resources.json`, and the control transcript.
pub fn read(dir: &Path) -> Evidence {
    let mut e = Evidence::default();
    let mut services: Vec<String> = Vec::new();
    let mut texts = String::new();
    if let Ok(rd) = std::fs::read_dir(dir.join("logs")) {
        let mut files: Vec<_> = rd.flatten().map(|d| d.path()).collect();
        files.sort();
        for f in files {
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let Some(svc) = name.strip_suffix(".log") else {
                continue;
            };
            let Ok(b) = std::fs::read(&f) else { continue };
            let t = String::from_utf8_lossy(&b[..b.len().min(1 << 20)]).into_owned();
            services.push(svc.to_string());
            if let Some(l) = log_loop(svc, &t) {
                e.loops.push(l);
            }
            texts.push_str(&t);
            texts.push('\n');
        }
    }
    e.reading = last_log_read(dir, &services);
    // memory: a program's own words, the kernel's, a thread in reclaim, the guest's counters
    if let Some(l) = crate::autogen::out_of_memory(&texts) {
        e.memory = Some(format!("a program ran out of memory ({l})"));
    }
    e.memory_checked
        .push("no service's log says that it ran out of memory".into());
    let r: Option<Value> = std::fs::read_to_string(dir.join("result.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let kernel: Vec<String> = r
        .as_ref()
        .and_then(|r| r["diagnosis"]["kernel"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if e.memory.is_none() {
        if let Some(l) = kernel.iter().find(|l| {
            let low = l.to_ascii_lowercase();
            low.contains("out of memory")
                || low.contains("oom-kill")
                || low.contains("killed process")
                || low.contains("page allocation failure")
        }) {
            e.memory = Some(format!("the kernel said: {}", l.trim()));
        }
    }
    e.memory_checked
        .push("the kernel killed nothing for memory".into());
    let stacks: Option<Value> =
        std::fs::read_to_string(dir.join(hydo_control::resources::STACKS_AT_END))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
    if let Some(s) = &stacks {
        if e.memory.is_none() {
            if let Some((comm, f)) = reclaiming(s) {
                e.memory = Some(format!(
                    "the thread {comm} was reclaiming memory ({f}) where the run ended"
                ));
            }
        }
        e.memory_checked
            .push("no thread was reclaiming memory where the run ended".into());
    }
    let res: Option<Value> = std::fs::read_to_string(dir.join("resources.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let Some((total, avail)) = res.as_ref().and_then(crate::ramfit::account_memory) {
        if total > 0 {
            if avail * 10 < total && e.memory.is_none() {
                e.memory = Some(format!(
                    "the guest had {} MiB of its {} MiB available",
                    avail / 1024,
                    total / 1024
                ));
            }
            e.memory_checked.push(format!(
                "at least {} MiB of the guest's {} MiB stayed available",
                avail / 1024,
                total / 1024
            ));
        }
    }
    e
}

fn mib(b: u64) -> String {
    format!("{:.1} MiB", b as f64 / (1u64 << 20) as f64)
}

/// The block of service `svc` in a manifest's text: its lines from `  - name: <svc>` to the next
/// service or top-level key.
fn service_block<'a>(manifest: &'a str, svc: &str) -> Vec<&'a str> {
    let head = format!("  - name: {svc}");
    let mut out = Vec::new();
    let mut inside = false;
    for l in manifest.lines() {
        if l.trim_end() == head {
            inside = true;
            continue;
        }
        if inside {
            if l.starts_with("  - name:") || (!l.starts_with(' ') && !l.trim().is_empty()) {
                break;
            }
            out.push(l);
        }
    }
    out
}

/// Whether the verdict is one that a busy guest gives: an engine's exit budget, a SPIN, or a
/// phase's host time (`TIMEOUT <phase>`, `ERROR host time <phase>: ...`).
pub fn busy_verdict(verdict: &str) -> bool {
    let v = verdict.trim_start_matches("HYDO-ORACLE: ");
    v.contains("exit budget exhausted")
        || v.contains("SPIN")
        || v.starts_with("TIMEOUT ")
        || hydo_engine::is_host_time(v)
}

/// Milestone 555 (tentative number): `--auto`'s words for a run without faults that ended with
/// the busy verdict `verdict` while services looped and nothing says that memory ran short: the
/// lines to print, the last of which says that `--auto` stops. None when no service looped, or
/// when the evidence names memory (then the earlier rules raise `guest.ram_mib`).
pub fn loop_advice(
    e: &Evidence,
    verdict: &str,
    manifest: &str,
    ram_mib: u64,
) -> Option<Vec<String>> {
    if !busy_verdict(verdict) || e.loops.is_empty() || e.memory.is_some() {
        return None;
    }
    let names: Vec<&str> = e.loops.iter().map(|l| l.service.as_str()).collect();
    let first = &e.loops[0];
    let mut out = vec![format!(
        "the run without faults did not pass ({verdict}), and the guest is not short of memory: {}, so guest.ram_mib stays {ram_mib}",
        e.memory_checked.join(", ")
    )];
    out.push(format!(
        "{} wrote one line again and again: `{}` ({} of the last {} lines of {}'s log, which grew to {})",
        if names.len() == 1 {
            format!("the service {}", names[0])
        } else {
            format!("the services {}", names.join(", "))
        },
        first.line,
        first.count,
        first.lines,
        first.service,
        mib(first.bytes)
    ));
    if let Some(r) = &e.reading {
        let size = e
            .loops
            .iter()
            .find(|l| l.service == r.service)
            .map(|l| format!(" of {}", mib(l.bytes)))
            .unwrap_or_default();
        out.push(format!(
            "when the run ended, hydo was reading {}'s log{size} through the serial port for its error scan (errors:), {} of it so far: a service that loops on an error fills its log, and the guest's time goes into the loop and into reading that log",
            r.service,
            mib(r.offset)
        ));
    }
    // a service that starts once the services it depends on have started, not once they are
    // ready, can start before their setup is done
    let early: Vec<String> = names
        .iter()
        .filter_map(|s| {
            let b = service_block(manifest, s);
            if !b
                .iter()
                .any(|l| l.trim_start().starts_with("start_after: started"))
            {
                return None;
            }
            let deps = b
                .iter()
                .find_map(|l| l.trim_start().strip_prefix("depends_on: "))
                .map(|d| d.trim().to_string())
                .unwrap_or_default();
            Some(format!("{s} (depends_on: {deps})"))
        })
        .collect();
    let start = if early.is_empty() {
        String::new()
    } else {
        format!(
            "; {} {} with start_after: started, so {} once {} dependencies have started, not once their ready: checks pass, as Compose's short depends_on does: without that line in hydo/hydo.yaml {} for them to be ready",
            early.join(" and "),
            if early.len() == 1 { "starts" } else { "start" },
            if early.len() == 1 { "it starts" } else { "they start" },
            if early.len() == 1 { "its" } else { "their" },
            if early.len() == 1 { "it waits" } else { "they wait" },
        )
    };
    out.push(format!(
        "a service that repeats one error is in a retry loop, and more memory or a larger exit budget does not end it; the line says what the service waits for, often the setup of another service (a schema, a migration) that it started before{start}. Fix the start order in hydo/hydo.yaml or the program, then run `hydo onboard --auto` again (the whole log: `hydo report hydo-out/auto/clean`)"
    ));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ERR: &str = "worker error: BullMQ: PostgreSQL schema \"bullmq\" is not initialized. Run the migrations explicitly or pass `migrate: true` on the connection.";

    fn looping_log(n: usize) -> String {
        let mut t = "[hydo: the first 692542065 bytes of the log left out]\nexplicitly or pass `migrate: true` on the connection.\n".to_string();
        for _ in 0..n {
            t.push_str(ERR);
            t.push('\n');
        }
        t
    }

    #[test]
    fn a_log_of_one_repeated_line_is_a_loop() {
        let l = log_loop("worker1", &looping_log(115)).unwrap();
        assert_eq!((l.count, l.lines), (115, 116));
        assert_eq!(l.line, ERR.chars().take(200).collect::<String>());
        assert!(l.bytes > 692_542_065);
        // lines that differ in a number are one line
        let t: String = (0..30)
            .map(|i| format!("2026-12-24 00:00:{i:02} retry {i} failed\n"))
            .collect();
        assert_eq!(log_loop("s", &t).unwrap().count, 30);
        // a log of many different lines, or a short one, is no loop
        let t: String = (0..30)
            .map(|i| format!("step {}\n", "x".repeat(i)))
            .collect();
        assert!(log_loop("s", &t).is_none());
        assert!(log_loop("s", &looping_log(5)).is_none());
    }

    #[test]
    fn the_advice_names_the_loop_and_keeps_the_ram() {
        let dir = std::env::temp_dir().join(format!("hydo-busyrun-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        std::fs::write(dir.join("logs/worker1.log"), looping_log(115)).unwrap();
        std::fs::write(dir.join("logs/worker2.log"), looping_log(115)).unwrap();
        std::fs::write(dir.join("logs/api.log"), "migrations done\napi on :3000\n").unwrap();
        std::fs::write(
            dir.join("control.jsonl"),
            "{\"at\":1,\"by\":\"main\",\"bytes\":\"{\\\"id\\\":4881,\\\"max\\\":3000,\\\"offset\\\":13545000,\\\"op\\\":\\\"read\\\",\\\"path\\\":\\\"/tmp/hydo/worker1.log\\\",\\\"v\\\":1}\\n\",\"id\":4881,\"n\":2,\"t\":\"send\"}\n{\"id\":4880,\"n\":3,\"send\":4880,\"t\":\"ack\"}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("stacks-at-end.json"),
            r#"{"stacks":{"threads":[{"comm":"init","kernel":[{"function":"io_serial_out+0x11"}]}]}}"#,
        )
        .unwrap();
        let e = read(&dir);
        assert_eq!(e.loops.len(), 2);
        assert_eq!(
            e.reading,
            Some(Reading {
                service: "worker1".into(),
                offset: 13_545_000
            })
        );
        assert!(e.memory.is_none(), "{e:?}");
        let manifest = "services:\n  - name: worker1\n    depends_on: [api]\n    start_after: started   # Compose's service_started\n    ready: \"true\"\n  - name: worker2\n    depends_on: [api]\n";
        let v = "ERROR check: exit budget exhausted (the guest was busy)";
        let said = loop_advice(&e, v, manifest, 1536).unwrap().join("\n");
        assert!(said.contains("guest.ram_mib stays 1536"), "{said}");
        assert!(
            said.contains("the services worker1, worker2 wrote one line again and again"),
            "{said}"
        );
        assert!(
            said.contains("(115 of the last 116 lines of worker1's log, which grew to 660."),
            "{said}"
        );
        assert!(said.contains("reading worker1's log of 660."), "{said}");
        assert!(said.contains("12.9 MiB of it so far"), "{said}");
        assert!(
            said.contains("worker1 (depends_on: [api]) starts with start_after: started"),
            "{said}"
        );
        assert!(!said.contains("worker2 (depends_on"), "{said}");
        // a passing run, a verdict of another kind, or evidence of memory: no advice
        assert!(loop_advice(&e, "ERROR service start (api)", manifest, 1536).is_none());
        assert!(loop_advice(&e, "TIMEOUT check", manifest, 1536).is_some());
        std::fs::write(
            dir.join("stacks-at-end.json"),
            r#"{"stacks":{"threads":[{"comm":"node","kernel":[{"function":"shrink_folio_list+0x2a"}]}]}}"#,
        )
        .unwrap();
        let e = read(&dir);
        assert_eq!(
            e.memory.as_deref(),
            Some("the thread node was reclaiming memory (shrink_folio_list+0x2a) where the run ended")
        );
        assert!(loop_advice(&e, v, manifest, 1536).is_none());
        std::fs::write(
            dir.join("logs/api.log"),
            "Out of memory: Killed process 77 (node)\n",
        )
        .unwrap();
        std::fs::remove_file(dir.join("stacks-at-end.json")).unwrap();
        let e = read(&dir);
        assert!(
            e.memory
                .as_deref()
                .unwrap()
                .starts_with("a program ran out of memory"),
            "{e:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
