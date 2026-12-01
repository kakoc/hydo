//! CLOCK: the realtime clock steps of `T=` (hydo-init.sh's T= branch of explore_run) and
//! `guest.clock_after_cut` (hydo/onboard/hydo-init-clock.sh), driven from the host.
//!
//! - `T=<at>:<delta>` before step `at`: read the clock (`date +%s`), set it to that value plus
//!   delta (`date -s @...`), read it again, log the jump, fail the run when the clock moved by
//!   more than 5 s off the request, and print the fault.clock_back or fault.clock_fwd record.
//!   The second read is the `clock_set` reply's time, which the agent reads right after setting
//!   the clock; when the set is refused, a `clock_get` reads it, as the shell's `date +%s` would.
//! - `T=<at>:@<point>` (Milestone 225): the same, with the delta that sets the clock to the
//!   point's next instant (`hydo_schedule::ClockPoint::next_after` of the first read).
//! - `guest.clock_after_cut`: at a power cut the first boot reads its clock after failed_ids
//!   (hydo-init-clock.sh appends `clock=<epoch>` to the acknowledged ids, so the acked line shows
//!   it); the recovery boot sets its clock to that epoch plus clock_after_cut seconds before it
//!   mounts the data disk. The epoch reaches the recovery conversation as a value
//!   ([`super::RecoveryInputs::clock`]), not as a token among the ids, so the controller does not
//!   write it into the guest's acked file (AMBIGUOUS, HANDOFF.md decision 21).
//!
//! Everything for clock_after_cut does nothing for a plan without it, because hydo-build splices
//! hydo-init-clock.sh only into such images. T= is part of hydo-init.sh itself.

use super::{call, die_oracle, faultlog, log, utc, xassert, Ctx, Step, F};
use hydo_agent_proto::msg::{ClockGet, ClockSet, Command, Reply};
use hydo_schedule::{ClockPoint, ServiceClockChange};

/// `$BB date +%s` (None when the agent cannot read the clock: the shell's empty output).
fn date_now(fx: &mut F<'_>) -> Step<Option<i64>> {
    Ok(match call(fx, Command::ClockGet(ClockGet {}))? {
        Ok(Reply::ClockGet(c)) => Some(c.sec),
        _ => None,
    })
}

/// The guest's realtime clock now (Milestone 263: a reboot carries it).
pub(super) fn now(fx: &mut F<'_>) -> Step<Option<i64>> {
    date_now(fx)
}

/// Set the realtime clock to `sec` (Milestone 263: a reboot's new boot continues the clock).
pub(super) fn set_to(fx: &mut F<'_>, sec: i64) -> Step<()> {
    let _ = call(
        fx,
        Command::ClockSet(ClockSet {
            sec: Some(sec),
            step: None,
        }),
    )?;
    Ok(())
}

fn text(v: Option<i64>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

/// The T= branch of explore_run before step `p`.
pub(super) fn clock_jump(fx: &mut F<'_>, p: i64, delta: i64) -> Step<()> {
    let m = faultlog::mark(fx)?;
    let tnow = date_now(fx)?;
    jump(fx, &format!("before step {p}"), tnow, delta, None)?;
    record(fx, m, &format!("before step {p}"), delta, None)
}

/// Milestone 415: the clock step's line of `$HYDO_FAULTS` (nothing without the key).
fn record(
    fx: &mut F<'_>,
    m: faultlog::Mark,
    at: &str,
    delta: i64,
    to: Option<&ClockPoint>,
) -> Step<()> {
    let mut fields = faultlog::place(at);
    fields.push(("change_ms", delta.saturating_mul(1000).to_string()));
    if let Some(t) = to {
        fields.push(("to", t.to_string()));
    }
    faultlog::record(fx, m, "clock", "guest", &fields)
}

/// A reaction's clock step (`A=...:clock+<s>`, Milestone 296): the T= step by `delta`, at the
/// reaction point instead of before a step; `at` names the point for the log line.
pub(super) fn clock_jump_at(fx: &mut F<'_>, at: &str, delta: i64) -> Step<()> {
    let m = faultlog::mark(fx)?;
    let tnow = date_now(fx)?;
    jump(fx, at, tnow, delta, None)?;
    record(fx, m, at, delta, None)
}

/// `T=<at>:@<point>` before step `p`: the clock is set to the point's next instant after the
/// clock's value (Milestone 225). The step is the difference, so the 5 s check, the records and
/// the log line are those of a step by that amount; the log line names the point too. A clock
/// that cannot be read steps from 0, as `clock_jump` does.
pub(super) fn clock_to(fx: &mut F<'_>, p: i64, to: &ClockPoint) -> Step<()> {
    let m = faultlog::mark(fx)?;
    let tnow = date_now(fx)?;
    let now = tnow.unwrap_or(0);
    let delta = to.next_after(now) - now;
    jump(fx, &format!("before step {p}"), tnow, delta, Some(to))?;
    record(fx, m, &format!("before step {p}"), delta, Some(to))
}

fn jump(
    fx: &mut F<'_>,
    at: &str,
    tnow: Option<i64>,
    delta: i64,
    to: Option<&ClockPoint>,
) -> Step<()> {
    let set = call(
        fx,
        Command::ClockSet(ClockSet {
            sec: Some(tnow.unwrap_or(0) + delta),
            step: None,
        }),
    )?;
    let tnew = match set {
        Ok(Reply::ClockSet(c)) => Some(c.sec),
        _ => {
            log(fx, "date -s failed");
            date_now(fx)?
        }
    };
    let point = to
        .map(|t| format!(" to {t} ({})", utc(tnow.unwrap_or(0) + delta)))
        .unwrap_or_default();
    log(
        fx,
        format!(
            "CLOCK JUMP of {delta}s{point} {at} (realtime {} -> {})",
            text(tnow),
            text(tnew)
        ),
    );
    let tdiff = tnew.unwrap_or(0) - tnow.unwrap_or(0) - delta;
    if !(-5..=5).contains(&tdiff) {
        return die_oracle(
            fx,
            format!(
                "HYDO-ORACLE: ERROR clock jump not applied ({} -> {}, wanted {delta})",
                text(tnow),
                text(tnew)
            ),
        );
    }
    if delta < 0 {
        xassert(
            fx,
            "reachable",
            "fault.clock_back",
            "the realtime clock was stepped backwards",
        );
    } else {
        xassert(
            fx,
            "reachable",
            "fault.clock_fwd",
            "the realtime clock was stepped forwards",
        );
    }
    Ok(())
}

/// The program that gives one service its own wall clock (Milestone 372, `clock: own`); the
/// image has it when a service asks for it (hydo-build stages `/bin/hydo-clock`).
pub(super) const HYDO_CLOCK: &str = "/bin/hydo-clock";

/// The file a service's own clock reads its offset from: `<offset ns> <drift ppm>` and a
/// newline. hydo-clock reads it at each read of the wall clock; a missing file is offset 0. It
/// is in the run directory, so a recovery boot and a reboot start every own clock at 0.
pub(super) fn service_file(ctx: &Ctx, svc: &str) -> String {
    format!("{}/clock.{svc}", ctx.plan.layout.dir)
}

/// The words put before a `clock: own` service's command: `hydo-clock <its file>`.
pub(super) fn own_clock_argv(ctx: &Ctx, svc: &str) -> Vec<String> {
    vec![HYDO_CLOCK.to_string(), service_file(ctx, svc)]
}

/// `T=<svc>@<at>:<change>` before step `p` (Milestone 372): the service's offset moves by a
/// step, or its drift changes, and the new values are written to its clock file, which its
/// processes read at their next read of the wall clock. `st` is the service's (offset in ms,
/// drift in ppm) so far in this boot. A step backwards or forwards gives the records of a
/// guest's clock step, so the explorer's and the report's counts of clock faults see it.
pub(super) fn service_clock(
    fx: &mut F<'_>,
    ctx: &Ctx,
    p: i64,
    svc: &str,
    st: &mut (i64, i64),
    change: &ServiceClockChange,
) -> Step<()> {
    let m = faultlog::mark(fx)?;
    let old = *st;
    match *change {
        ServiceClockChange::Step(ms) => st.0 = st.0.saturating_add(ms),
        ServiceClockChange::Drift(ppm) => st.1 = ppm,
    }
    let path = service_file(ctx, svc);
    let line = format!("{} {}\n", st.0.saturating_mul(1_000_000), st.1);
    let ok = matches!(
        call(fx, super::write_cmd(&path, &line, false))?,
        Ok(Reply::Write(_))
    );
    if !ok {
        return die_oracle(
            fx,
            format!("HYDO-ORACLE: ERROR the clock of {svc} could not be set ({path})"),
        );
    }
    log(
        fx,
        format!(
            "CLOCK of {svc} {change} before step {p} (offset {} ms -> {} ms, drift {} ppm -> {} \
             ppm)",
            old.0, st.0, old.1, st.1
        ),
    );
    // Milestone 415: the line of `$HYDO_FAULTS`, with the service's offset and drift after it
    let mut fields = faultlog::step(p);
    match *change {
        ServiceClockChange::Step(ms) => fields.push(("change_ms", ms.to_string())),
        ServiceClockChange::Drift(ppm) => fields.push(("change_ppm", ppm.to_string())),
    }
    fields.push(("offset_ms", st.0.to_string()));
    fields.push(("drift_ppm", st.1.to_string()));
    faultlog::record(fx, m, "clock", svc, &fields)?;
    match *change {
        ServiceClockChange::Step(ms) if ms < 0 => xassert(
            fx,
            "reachable",
            "fault.clock_back",
            "the realtime clock was stepped backwards",
        ),
        ServiceClockChange::Step(_) => xassert(
            fx,
            "reachable",
            "fault.clock_fwd",
            "the realtime clock was stepped forwards",
        ),
        ServiceClockChange::Drift(_) => {}
    }
    Ok(())
}

/// hydo-init-clock.sh's failed_ids on the power-cut path: the first boot's clock at the cut.
/// Ok(None) for a plan without clock_after_cut; Ok(Some(None)) when the clock could not be read.
pub(super) fn at_cut(fx: &mut F<'_>, ctx: &Ctx) -> Step<Option<Option<i64>>> {
    if ctx.plan.clock_after_cut.is_none() {
        return Ok(None);
    }
    Ok(Some(date_now(fx)?))
}

/// The `clock=<epoch>` line hydo-init-clock.sh appends to $HYDO_ACKED ("" without the feature).
pub(super) fn acked_token(c: Option<Option<i64>>) -> String {
    match c {
        None => String::new(),
        Some(v) => format!("clock={}\n", text(v)),
    }
}

/// The `clock=<epoch>` token of the recovery boot's oracle command, as the shell logs it.
pub(super) fn oracle_token(ctx: &Ctx) -> Option<String> {
    ctx.plan
        .clock_after_cut
        .map(|_| format!("clock={}", text(ctx.carried.clock)))
}

/// hydo-init-clock.sh's mount_data in the recovery boot: the clock continues from the first
/// boot's clock at the cut plus the time the machine was off.
pub(super) fn recovery_clock(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let Some(after) = ctx.plan.clock_after_cut else {
        return Ok(());
    };
    // `case "$c" in ""|*[!0-9]*) c=$HYDO_CLOCK_START;; esac`
    let c = ctx
        .carried
        .clock
        .filter(|c| *c >= 0)
        .unwrap_or(ctx.plan.clock_start);
    let r = call(
        fx,
        Command::ClockSet(ClockSet {
            sec: Some(c + after),
            step: None,
        }),
    )?;
    if let Ok(Reply::ClockSet(s)) = r {
        log(
            fx,
            format!(
                "recovery boot: realtime clock set to {} (first boot at the cut: {c}, +{after}s)",
                utc(s.sec)
            ),
        );
    }
    Ok(())
}
