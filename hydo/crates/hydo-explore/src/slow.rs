//! Milestone 461 (tentative number): the line a worker prints while one run takes long. In bug
//! campaign Q, `hydo explore --vcpus 4 --turns --timing` ran no schedule in 10 minutes and printed
//! nothing that said why: a drawn turn of a few hundred guest branches made one run of a
//! CPU-heavy test take longer than the engine's limit. A worker now names the run, its schedule
//! and its turn after [`FIRST_S`] seconds, and again each time that time has doubled. The lines go
//! to stderr only, so no record of the exploration changes.

use hydo_engine::EngineKind;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// The host seconds after which a run gets its first line.
pub const FIRST_S: u64 = 60;

/// The default vCPU turn of `kind`: hvx's in guest branches (hvx.c `HVX_SCHED_QUANTUM`), the KVM
/// engine's in counted exits.
fn default_turn(kind: EngineKind) -> u64 {
    match kind {
        EngineKind::Kvm => crate::gen::KVM_Q_DEFAULT as u64,
        _ => crate::gen::Q_DEFAULT as u64,
    }
}

/// The turn length `q=` of a schedule's text, when it has one.
fn turn_of(schedule: &str) -> Option<u64> {
    let host = schedule.split('|').next()?;
    host.split_whitespace()
        .find_map(|t| t.strip_prefix("q="))
        .and_then(|v| v.parse().ok())
}

/// The line for run `tag` of worker `worker` after `secs` seconds.
pub fn line(
    worker: usize,
    tag: &str,
    schedule: &str,
    secs: u64,
    vcpus: u32,
    kind: EngineKind,
) -> String {
    let mut l = format!("worker {worker}: {tag} has run for {secs} s: {schedule}");
    if let Some(q) = turn_of(schedule).filter(|_| vcpus > 1) {
        let d = default_turn(kind);
        let unit = if kind == EngineKind::Kvm {
            "counted exits"
        } else {
            "guest branches"
        };
        // Milestone 462 (tentative number): on KVM a short turn does not make a run slow (the
        // engine switches vCPUs at exits on one thread), so the line only names it there
        if q > 0 && q < d && kind != EngineKind::Kvm {
            // every engine has the option since Milestone 462 (tentative number)
            l.push_str(&format!(
                " (turns of q={q} {unit} on {vcpus} vCPUs, {} times shorter than the default \
                 {d}: each turn's end costs the host a switch, so such a run is slow; \
                 --run-limit SECS ends it sooner)",
                d / q
            ));
        } else {
            l.push_str(&format!(" (turns of q={q} {unit} on {vcpus} vCPUs)"));
        }
    }
    l
}

/// A run in progress: a thread that prints [`line`] at [`FIRST_S`] seconds and at each doubling,
/// until the guard is dropped.
pub struct Watch {
    _stop: Sender<()>,
}

impl Watch {
    pub fn start(worker: usize, tag: &str, schedule: &str, vcpus: u32, kind: EngineKind) -> Watch {
        let (tx, rx) = channel::<()>();
        let (tag, schedule) = (tag.to_string(), schedule.to_string());
        let t0 = Instant::now();
        std::thread::spawn(move || {
            let mut at = FIRST_S;
            loop {
                let wait = Duration::from_secs(at).saturating_sub(t0.elapsed());
                match rx.recv_timeout(wait) {
                    Err(RecvTimeoutError::Timeout) => {
                        eprintln!("{}", line(worker, &tag, &schedule, at, vcpus, kind));
                        at *= 2;
                    }
                    _ => return,
                }
            }
        });
        Watch { _stop: tx }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_a_short_turn() {
        let l = line(
            0,
            "seed-3",
            "disk=none q=1024 qs=7 | run",
            60,
            4,
            EngineKind::Hvx,
        );
        assert!(
            l.starts_with("worker 0: seed-3 has run for 60 s: disk=none q=1024 qs=7 | run (turns of q=1024 guest branches on 4 vCPUs, 1024 times shorter"),
            "{l}"
        );
        assert!(l.contains("--run-limit"), "{l}");
        let k = line(1, "seed-9", "disk=none q=16 | run", 120, 2, EngineKind::Kvm);
        assert!(
            k.ends_with(" (turns of q=16 counted exits on 2 vCPUs)"),
            "{k}"
        );
        let long = line(
            0,
            "seed-1",
            "disk=none q=1500000 | run",
            60,
            2,
            EngineKind::Hvx,
        );
        assert!(
            long.ends_with("(turns of q=1500000 guest branches on 2 vCPUs)"),
            "{long}"
        );
        let plain = line(
            0,
            "seed-1",
            "disk=none tj=5 | run q=7",
            60,
            1,
            EngineKind::Hvx,
        );
        assert_eq!(
            plain,
            "worker 0: seed-1 has run for 60 s: disk=none tj=5 | run q=7"
        );
    }
}
