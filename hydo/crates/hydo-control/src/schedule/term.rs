//! Graceful stops (Milestone 401): `K=<target>@<at>+<down>:term` before a step and the reaction
//! `A=<event>[+<ms>]:term-<svc>` at an event.
//!
//! A graceful stop is what `docker stop`, a rolling restart or an upgrade does to a service: it
//! gets SIGTERM and time to finish its work. hydo sends SIGTERM to the service's main process
//! (the process it started, a container's process 1), as `docker stop` does, and waits until it
//! ends; when it still runs [`super::upgrade::GRACE_MS`] of guest time later (a
//! thread of the flow, `term-grace:<svc>`, whose grace period is a `sleep` in the guest), it gets
//! SIGKILL. The service is down after that as after `K=`: `K=...:term` starts it again before
//! step at+down, and a reaction's service stays down until the heal's restart pass, as after
//! `kill-<svc>`. A restart policy's supervisor leaves that exit to the schedule, as it leaves a
//! kill's (the service is marked as stopped by hydo).
//!
//! A run without `:term` and without `term-<svc>` takes none of these paths, so its transcript is
//! the one it had before.
//!
//! Milestone 424: before, SIGTERM went to every process of the service's tree at once, also to
//! a Celery worker's pool child (`Process 'ForkPoolWorker-9' exited with 'signal 15
//! (SIGTERM)'`), while `docker stop` signals process 1 only, whose warm shutdown waits for the
//! running task. Now the main process alone gets SIGTERM. The agent signals a process by its
//! handle and names no pid, so the controller stops the main process alone (SIGSTOP, which only
//! it has then among the agent's children that lead a session), and a busybox script finds that
//! stopped session leader, sends it SIGTERM and SIGCONT and prints its pid, which is the
//! session's id. When the main process has ended, by itself or by the grace period's SIGKILL,
//! the script kills every process left in that session, as the end of a container's process 1
//! ends every other process in it. When the script finds no such process or several (another
//! service stopped by a pause at the same moment), the service gets SIGCONT and the SIGTERM to
//! its whole tree, as before.

use super::{bb, call, env, log, run, running, svc_sig, upgrade, xassert, Ctx, Part, F};
use crate::flow::Step;
use hydo_agent_proto::msg::{Command, Sig, Signal};

/// The declaration of a graceful stop's assertion (only for a schedule with one).
pub(super) const TERM_DECL: (&str, &str, &str) = (
    "reachable",
    "fault.stopped_gracefully",
    "a service was stopped gracefully (SIGTERM)",
);

pub(super) fn label(svc: &str) -> String {
    format!("term-grace:{svc}")
}

/// Stop `svc` gracefully `when` (the words of the log line: "before step 20", "at the reaction
/// A=..."). A service that is not running is left as it is.
pub(super) fn stop(fx: &mut F<'_>, ctx: &Ctx, svc: &str, when: &str) -> Step<()> {
    if !fx.effect_bool(|h, f| running(h, f, svc)) {
        log(fx, format!("{svc} is not running {when}; not stopped"));
        return Ok(());
    }
    // the restart policies' supervisors and the heal see a process hydo ended (as after K=)
    let s = svc.to_string();
    let spawn = fx.effect_text(|h, _| {
        let v = h.services.get_mut(&s).expect("a running service");
        v.killed = true;
        v.spawn.to_string()
    });
    log(fx, format!("STOPPING {svc} gracefully {when} (SIGTERM)"));
    let m = super::faultlog::mark(fx)?;
    let sid = term_main(fx, ctx, svc)?;
    let grace = fx.start(Part::TermGrace {
        svc: svc.to_string(),
        spawn: spawn.parse().unwrap_or(0),
    })?;
    fx.until(|h, f| !running(h, f, svc))?;
    fx.cancel(grace);
    if let Some(sid) = sid {
        // the rest of the service's processes end with it, as in a container
        let e = env(fx, ctx, &[]);
        run(fx, rest_argv(ctx, sid), e, None)?;
    }
    log(fx, format!("STOPPED {svc} gracefully {when}"));
    // Milestone 415: the line of `$HYDO_FAULTS` (its `after` is once the service has ended)
    super::faultlog::record(fx, m, "stop", svc, &super::faultlog::place(when))?;
    xassert(fx, TERM_DECL.0, TERM_DECL.1, TERM_DECL.2);
    Ok(())
}

/// SIGTERM to `svc`'s main process alone (Milestone 424): its session's id (the main process's
/// pid), or None when the main process could not be told apart, and the whole tree got SIGTERM
/// as before.
fn term_main(fx: &mut F<'_>, ctx: &Ctx, svc: &str) -> Step<Option<u64>> {
    let stop = call(fx, signal(svc, Sig::Stop, false, true))?;
    if stop.is_err() {
        // it ended just now: the wait below sees it
        return Ok(None);
    }
    let e = env(fx, ctx, &[]);
    let r = run(fx, main_argv(ctx), e, Some(200))?;
    match r.out.trim().parse::<u64>() {
        Ok(sid) if r.status == 0 => Ok(Some(sid)),
        _ => {
            log(
                fx,
                format!(
                    "{svc}: its main process was not found alone ({}): SIGTERM to its tree",
                    r.out.trim()
                ),
            );
            call(fx, signal(svc, Sig::Cont, false, false))?.ok();
            svc_sig(fx, svc, Sig::Term)?;
            Ok(None)
        }
    }
}

fn signal(h: &str, sig: Sig, tree: bool, wait_stopped: bool) -> Command {
    Command::Signal(Signal {
        h: h.into(),
        sig,
        tree,
        wait_stopped: wait_stopped.then_some(true),
    })
}

/// The busybox loop over `/proc` that reads each process's state, parent and session (the
/// fields after the command's name in `/proc/<pid>/stat`) into `$1`, `$2` and `$4`, and runs
/// `body` with the pid in `$p`.
fn each_process(b: &str, body: &str) -> String {
    format!(
        "for d in /proc/[0-9]*; do p=${{d#/proc/}}; s=$({b} cat $d/stat 2>/dev/null) || continue; \
         s=${{s##*) }}; set -- $s; {body}; done"
    )
}

/// The script that finds the stopped main process: a child of the agent (the script's parent)
/// that leads its session and is stopped. It sends that process SIGTERM, then SIGCONT, and
/// prints its pid; else it prints `none` or `several` (exit status 1).
pub(super) fn main_script(b: &str) -> String {
    let find = each_process(
        b,
        "[ \"$1\" = T ] && [ \"$2\" = \"$a\" ] && [ \"$4\" = \"$p\" ] || continue; \
         [ -z \"$f\" ] || { echo several; exit 1; }; f=$p",
    );
    format!(
        "a=$PPID; f=; {find}; [ -n \"$f\" ] || {{ echo none; exit 1; }}; \
         {b} kill -TERM $f; {b} kill -CONT $f; echo $f"
    )
}

/// The script that kills every process left in session `sid`.
pub(super) fn rest_script(b: &str, sid: u64) -> String {
    let kill = each_process(b, &format!("[ \"$4\" = {sid} ] && {b} kill -KILL $p"));
    format!("{kill}; exit 0")
}

fn main_argv(ctx: &Ctx) -> Vec<String> {
    let b = bb(ctx);
    vec![b.clone(), "sh".into(), "-c".into(), main_script(&b)]
}

fn rest_argv(ctx: &Ctx, sid: u64) -> Vec<String> {
    let b = bb(ctx);
    vec![b.clone(), "sh".into(), "-c".into(), rest_script(&b, sid)]
}

/// The grace period after SIGTERM (`Part::TermGrace`): the same as an upgrade's.
pub(super) fn grace(fx: &mut F<'_>, ctx: &super::Ctx, svc: &str, spawn: u64) -> Step<()> {
    upgrade::grace(fx, ctx, svc, spawn)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{main_script, rest_script};
    use std::process::{Command, Stdio};

    /// The session of each process, from `/proc/<pid>/stat`.
    fn in_session(sid: u64) -> Vec<u64> {
        let mut out = Vec::new();
        for e in std::fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u64>() else {
                continue;
            };
            let Ok(s) = std::fs::read_to_string(e.path().join("stat")) else {
                continue;
            };
            let f: Vec<&str> = s[s.rfind(')').unwrap() + 2..].split(' ').collect();
            if f[3] == sid.to_string() && f[0] != "Z" {
                out.push(pid);
            }
        }
        out
    }

    /// Milestone 424: the scripts of a graceful stop on real processes. The main process (a
    /// shell that leads its session and waits for its child) is stopped; the script finds it
    /// among its parent's children, gives it SIGTERM and SIGCONT and prints its pid; the child
    /// gets no SIGTERM and is left in the session, which the second script empties. `env` stands
    /// in for busybox (`env cat`, `env kill`).
    #[test]
    fn the_main_process_alone_gets_sigterm_then_the_rest_is_killed() {
        let mut main = Command::new("setsid")
            .args(["sh", "-c", "sleep 300 & wait"])
            .spawn()
            .unwrap();
        let pid = main.id() as u64;
        let t0 = std::time::Instant::now();
        while in_session(pid).len() < 2 {
            assert!(t0.elapsed().as_secs() < 10, "the child did not start");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(Command::new("kill")
            .args(["-STOP", &pid.to_string()])
            .status()
            .unwrap()
            .success());
        let t0 = std::time::Instant::now();
        loop {
            let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
            if s[s.rfind(')').unwrap() + 2..].starts_with('T') {
                break;
            }
            assert!(t0.elapsed().as_secs() < 10, "not stopped: {s}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let out = Command::new("sh")
            .args(["-c", &main_script("env")])
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), pid.to_string());
        let st = main.wait().unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(st.signal(), Some(15), "{st:?}");
        let left = in_session(pid);
        assert_eq!(left.len(), 1, "the shell's child is still there: {left:?}");
        let out = Command::new("sh")
            .args(["-c", &rest_script("env", pid)])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let t0 = std::time::Instant::now();
        while !in_session(pid).is_empty() {
            assert!(t0.elapsed().as_secs() < 10, "{:?}", in_session(pid));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // no stopped child: none
        let out = Command::new("sh")
            .args(["-c", &main_script("env")])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "none");
    }
}
