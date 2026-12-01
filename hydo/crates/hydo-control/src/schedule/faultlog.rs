//! Milestone 415: the faults of a run, for its own checks (`guest.faults_file: true`; `hydo guide
//! checks`).
//!
//! A check that judges a result against what was done to the system needs to know what was done:
//! whether the server was killed or lost its power, and where the clock stood before and after a
//! step. Without this file each client wrote its own marks (the Prometheus, Valkey, Iggy,
//! Temporal and Dragonfly examples), and two of Prometheus's rules were wrong before it did.
//!
//! With the key, the controller appends one line to the guest file `$HYDO_FAULTS` for every
//! fault it makes and for every end of one, right after it made it, and prints the same line on
//! the console as `HYDO-FAULT <line>` for the host's checks. A line is
//!
//! ```text
//! <kind> <target> boot=<n> [<field>=<value> ...] wall_before_ms=<ms> up_before_ms=<ms> wall_after_ms=<ms> up_after_ms=<ms>
//! ```
//!
//! `wall_*` is the guest's realtime clock in milliseconds since 1970 and `up_*` its monotonic
//! clock in milliseconds since the boot, read by the agent just before and just after the fault.
//! The fields between name where the fault was made (`step=<n>`: before workload step n; a timer
//! adds `timer_ms`; a reaction gives `reaction=<token>`) and what it did (a clock step's
//! `change_ms`, one service's clock's `offset_ms` and `drift_ppm`, a corruption's `how`, an
//! upgrade's `version`, a network fault's `netem`). Every value comes from the schedule and from
//! the agent's replies, so a replay writes the same file.
//!
//! A power cut carries the first boot's lines into the recovery boot, whose file starts with them
//! and then has the cut's line: its `before` times are the first boot's at the cut, its `after`
//! times the recovery boot's when its clock is set.
//!
//! Without the key nothing here sends a command, prints a line or sets a variable, so a run sends
//! the same commands as before.

use super::{call, chunks, post, write_cmd, Ctx, Step, F};
use crate::flow::Memo;
use hydo_agent_proto::msg::{ClockGet, Command, Reply};

/// The console line of one record, for the host's checks.
pub const RECORD: &str = "HYDO-FAULT";
/// The report line that hands a power cut's first half (its kind, target, place and `before`
/// times) to the recovery boot, which completes it.
pub const CUT_PREFIX: &str = "hydo-explore-faults-cut:";

/// Whether the plan asks for the file.
pub(super) fn on(ctx: &Ctx) -> bool {
    ctx.plan.faults_file
}

/// The guest file (`$HYDO_FAULTS`).
pub(super) fn file(ctx: &Ctx) -> String {
    format!("{}/faults", ctx.plan.layout.dir)
}

/// The guest's two clocks at one moment, in ms: realtime and monotonic. None when the agent
/// could not read them (the fields then say `-`), or without the key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Mark(Option<(i64, u64)>);

/// Read the guest's clocks (no command without the key).
pub(super) fn mark(fx: &mut F<'_>) -> Step<Mark> {
    let ctx = fx.shared.ctx.clone();
    if !on(&ctx) {
        return Ok(Mark(None));
    }
    Ok(Mark(match call(fx, Command::ClockGet(ClockGet {}))? {
        Ok(Reply::ClockGet(c)) => Some((c.sec * 1000 + i64::from(c.nsec / 1_000_000), c.mono_ms)),
        _ => None,
    }))
}

fn times(m: Mark, which: &str) -> String {
    match m.0 {
        Some((w, u)) => format!("wall_{which}_ms={w} up_{which}_ms={u}"),
        None => format!("wall_{which}_ms=- up_{which}_ms=-"),
    }
}

/// The boot of this conversation in the run: 1 for the first, one more for a recovery boot after
/// a power cut and for every reboot the guest asked for.
fn boot(ctx: &Ctx) -> u32 {
    let rec = matches!(ctx.conv, super::Conversation::Recovery { .. });
    1 + ctx.reboots + u32::from(rec)
}

/// A line's text up to its `before` times (a value with a space would split the line, so a
/// space in a value is written as `_`).
fn head(ctx: &Ctx, kind: &str, target: &str, fields: &[(&str, String)]) -> String {
    let mut s = format!("{kind} {} boot={}", word(target), boot(ctx));
    for (k, v) in fields {
        s.push_str(&format!(" {k}={}", word(v)));
    }
    s
}

fn word(v: &str) -> String {
    if v.is_empty() {
        "-".into()
    } else {
        v.replace(char::is_whitespace, "_")
    }
}

/// The fields of a place given in the controller's log words: `before step <n>` gives `step=<n>`,
/// `at the reaction A=<token>` gives `reaction=<token>`, anything else `at=<words>`.
pub(super) fn place(when: &str) -> Vec<(&'static str, String)> {
    if let Some(n) = when.strip_prefix("before step ") {
        if n.parse::<i64>().is_ok() {
            return vec![("step", n.to_string())];
        }
    }
    if when == "at the end" {
        return vec![("at", "end".to_string())];
    }
    if let Some(t) = when.strip_prefix("at the reaction A=") {
        return vec![("reaction", t.to_string())];
    }
    vec![("at", when.to_string())]
}

/// `step=<p>`.
pub(super) fn step(p: i64) -> Vec<(&'static str, String)> {
    vec![("step", p.to_string())]
}

/// Record one fault made between `before` and now: read the clocks again, append the line to
/// the guest file and print it on the console. Nothing without the key.
pub(super) fn record(
    fx: &mut F<'_>,
    before: Mark,
    kind: &str,
    target: &str,
    fields: &[(&str, String)],
) -> Step<()> {
    let ctx = fx.shared.ctx.clone();
    if !on(&ctx) {
        return Ok(());
    }
    let after = mark(fx)?;
    let line = format!(
        "{} {} {}",
        head(&ctx, kind, target, fields),
        times(before, "before"),
        times(after, "after")
    );
    write(fx, &ctx, line)
}

fn write(fx: &mut F<'_>, ctx: &Ctx, line: String) -> Step<()> {
    let l = line.clone();
    fx.effect(move |h, _| {
        h.faults.push(l);
        Memo::Unit
    });
    post(fx, write_cmd(&file(ctx), &format!("{line}\n"), true))?;
    fx.report(format!("{RECORD} {line}"));
    Ok(())
}

/// At the start of a conversation: the file, empty, or with the lines a power cut carried.
pub(super) fn start(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    if !on(ctx) {
        return Ok(());
    }
    post(fx, write_cmd(&file(ctx), "", false))?;
    let text: String = ctx
        .carried
        .faults
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    for c in chunks(&text) {
        post(fx, write_cmd(&file(ctx), &c, true))?;
    }
    fx.effect(|h, _| {
        h.faults = h.ctx.carried.faults.clone();
        Memo::Unit
    });
    Ok(())
}

/// At a power cut, before the services are frozen: the cut's first half, for the recovery boot
/// ([`CUT_PREFIX`]). Nothing without the key.
pub(super) fn cut(fx: &mut F<'_>, fields: &[(&str, String)]) -> Step<Option<String>> {
    let ctx = fx.shared.ctx.clone();
    if !on(&ctx) {
        return Ok(None);
    }
    let before = mark(fx)?;
    let half = format!(
        "{} {}",
        head(&ctx, "cut", "guest", fields),
        times(before, "before")
    );
    fx.report(format!("{CUT_PREFIX} {half}"));
    Ok(Some(half))
}

/// In the recovery boot, once its clock is set: the cut's line, completed with this boot's
/// times. A cut that the engine made (the data disk's power, `cf=`) carries no first half; its
/// line then has no `before` times.
pub(super) fn cut_done(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    if !on(ctx) {
        return Ok(());
    }
    let half = ctx.carried.cut.clone().unwrap_or_else(|| {
        format!(
            "cut disk boot={} {}",
            boot(ctx) - 1,
            times(Mark(None), "before")
        )
    });
    let after = mark(fx)?;
    write(fx, ctx, format!("{half} {}", times(after, "after")))
}

/// The records of a transcript, in order: the `HYDO-FAULT` report lines, and its power cut's
/// first half.
pub fn of_transcript(t: &crate::Transcript) -> (Vec<String>, Option<String>) {
    let mut lines = Vec::new();
    let mut cut = None;
    for r in &t.records {
        if let crate::Record::Report { line, .. } = r {
            if let Some(l) = line.strip_prefix(RECORD).and_then(|l| l.strip_prefix(' ')) {
                lines.push(l.to_string());
            } else if let Some(l) = line.strip_prefix(CUT_PREFIX) {
                cut = Some(l.trim_start().to_string());
            }
        }
    }
    (lines, cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_words_of_a_place_give_its_fields() {
        assert_eq!(place("before step 12"), vec![("step", "12".to_string())]);
        assert_eq!(
            place("at the reaction A=prom.write_acked+100:kill-prometheus"),
            vec![(
                "reaction",
                "prom.write_acked+100:kill-prometheus".to_string()
            )]
        );
        assert_eq!(place("at the end"), vec![("at", "end".to_string())]);
        assert_eq!(
            place("after the heal"),
            vec![("at", "after the heal".to_string())]
        );
        assert_eq!(word("a b\tc"), "a_b_c");
        assert_eq!(word(""), "-");
    }

    #[test]
    fn unread_clocks_are_dashes() {
        assert_eq!(
            times(Mark(None), "before"),
            "wall_before_ms=- up_before_ms=-"
        );
        assert_eq!(
            times(Mark(Some((1767225712345, 81234))), "after"),
            "wall_after_ms=1767225712345 up_after_ms=81234"
        );
    }
}
