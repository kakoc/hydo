//! Graceful stops (Milestone 401): `K=<target>@<at>+<down>:term` before a step and the reaction
//! `A=<event>[+<ms>]:term-<svc>` at an event.
//!
//! A graceful stop is what `docker stop`, a rolling restart or an upgrade does to a service: it
//! gets SIGTERM and time to finish its work. hydo sends SIGTERM to the service's process tree and
//! waits until it ends; when it still runs [`super::upgrade::GRACE_MS`] of guest time later (a
//! thread of the flow, `term-grace:<svc>`, whose grace period is a `sleep` in the guest), it gets
//! SIGKILL. The service is down after that as after `K=`: `K=...:term` starts it again before
//! step at+down, and a reaction's service stays down until the heal's restart pass, as after
//! `kill-<svc>`. A restart policy's supervisor leaves that exit to the schedule, as it leaves a
//! kill's (the service is marked as stopped by hydo).
//!
//! A run without `:term` and without `term-<svc>` takes none of these paths, so its transcript is
//! the one it had before.

use super::{log, running, svc_sig, upgrade, xassert, Part, F};
use crate::flow::Step;
use hydo_agent_proto::msg::Sig;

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
pub(super) fn stop(fx: &mut F<'_>, svc: &str, when: &str) -> Step<()> {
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
    svc_sig(fx, svc, Sig::Term)?;
    let grace = fx.start(Part::TermGrace {
        svc: svc.to_string(),
        spawn: spawn.parse().unwrap_or(0),
    })?;
    fx.until(|h, f| !running(h, f, svc))?;
    fx.cancel(grace);
    log(fx, format!("STOPPED {svc} gracefully {when}"));
    // Milestone 415: the line of `$HYDO_FAULTS` (its `after` is once the service has ended)
    super::faultlog::record(fx, m, "stop", svc, &super::faultlog::place(when))?;
    xassert(fx, TERM_DECL.0, TERM_DECL.1, TERM_DECL.2);
    Ok(())
}

/// The grace period after SIGTERM (`Part::TermGrace`): the same as an upgrade's.
pub(super) fn grace(fx: &mut F<'_>, ctx: &super::Ctx, svc: &str, spawn: u64) -> Step<()> {
    upgrade::grace(fx, ctx, svc, spawn)
}
