//! Changes of a cluster's members (Milestone 401): `J=<target>@<at>[+<back>]`.
//!
//! A group of the manifest can name the system's own commands that remove one member from the
//! cluster and add it again (`groups[].remove:`, `groups[].add:`), as an operator runs them:
//! `DELETE /remove`, `etcdctl member remove`, `CLUSTER FORGET`. Before step at the controller
//! resolves the token's target (a member, a list, or a selector of the group, as for `K=`) and
//! runs the group's `remove:` command once for each member, in the guest's own namespace, with
//! the member's service name in `$HYDO_MEMBER`, its `addr:` in `$HYDO_MEMBER_ADDR` and the
//! group's name in `$HYDO_GROUP`. The command may run while the member is down (a kill or a power
//! loss of it), which is what an operator does about a node that failed. With `+back` the group's
//! `add:` command runs the same way before step at+back; without it hydo adds nothing, and the
//! member comes back only as the system brings it back (its own start flags, for example).
//!
//! A command's exit status and the last line of its output are logged (`REMOVED <svc> from the
//! group <g> before step 22 (remove: exit 0)`), so the control transcript records what the change
//! did; a command that fails or times out is logged and the run goes on, as an operator's failed
//! command leaves the cluster as it is. The checks then judge whatever the cluster made of it.
//! A run without `J=` takes none of these paths.

use super::{bb, env, log, run, run_argv, targets, xassert, Ctx, F};
use crate::flow::Step;
use crate::plan::PlanGroup;
use hydo_schedule::Target;

/// The declaration of a membership change's assertion (only for a schedule with `J=`).
pub(super) const MEMBER_DECL: (&str, &str, &str) = (
    "reachable",
    "fault.member_removed",
    "a member was removed from its cluster by the group's remove: command (J=)",
);

/// How long one `remove:` or `add:` command may run, in seconds of guest time.
pub(super) const MEMBER_TIMEOUT_S: u32 = 120;
/// The most output of a command kept.
const CAPTURE: u32 = 4096;

/// The group whose `remove:` acts on `svc` for the target `t`: the target's own group for a
/// selector, else the first group with `remove:` that has `svc` as a member.
pub(super) fn group_of<'a>(ctx: &'a Ctx, t: &Target, svc: &str) -> Option<&'a PlanGroup> {
    match t {
        Target::Group { group, .. } => ctx.plan.group(group),
        _ => ctx
            .plan
            .groups
            .iter()
            .find(|g| !g.remove.is_empty() && g.services.iter().any(|s| s == svc)),
    }
}

/// Run the group's `remove:` (or with `add`, its `add:`) command for each of `svcs`, `when`
/// ("before step 22").
pub(super) fn change(
    fx: &mut F<'_>,
    ctx: &Ctx,
    t: &Target,
    svcs: &[String],
    add: bool,
    when: &str,
) -> Step<()> {
    for svc in svcs {
        let Some(g) = group_of(ctx, t, svc).cloned() else {
            log(
                fx,
                format!("J: {svc} is a member of no group with remove:, ignored"),
            );
            continue;
        };
        let (key, cmd) = if add {
            ("add", g.add.clone())
        } else {
            ("remove", g.remove.clone())
        };
        if cmd.is_empty() {
            log(
                fx,
                format!(
                    "J: the group {} has no {key}: command, so {svc} is not changed {when}",
                    g.name
                ),
            );
            continue;
        }
        let addr = ctx
            .plan
            .service(svc)
            .map(|s| s.addr.clone())
            .unwrap_or_default();
        let e = env(
            fx,
            ctx,
            &[
                ("HYDO_MEMBER", svc.clone()),
                ("HYDO_MEMBER_ADDR", addr),
                ("HYDO_GROUP", g.name.clone()),
            ],
        );
        let mut argv = vec![bb(ctx), "timeout".into(), MEMBER_TIMEOUT_S.to_string()];
        argv.extend(run_argv(ctx, &cmd));
        let m = super::faultlog::mark(fx)?;
        let r = run(fx, argv, e, Some(CAPTURE))?;
        // Milestone 415: the line of `$HYDO_FAULTS`, with the command's exit status
        let mut fields = super::faultlog::place(when);
        fields.push(("group", g.name.clone()));
        fields.push(("exit", r.status.to_string()));
        super::faultlog::record(fx, m, key, svc, &fields)?;
        let last = r
            .out
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .unwrap_or("")
            .chars()
            .take(200)
            .collect::<String>();
        let said = if last.is_empty() {
            String::new()
        } else {
            format!(": {last}")
        };
        let (what, dir) = if add {
            ("ADDED", "to")
        } else {
            ("REMOVED", "from")
        };
        if r.status == 0 {
            log(
                fx,
                format!(
                    "{what} {svc} {dir} the group {} {when} ({key}: exit 0{said})",
                    g.name
                ),
            );
        } else {
            log(
                fx,
                format!(
                    "{key}: of {svc} in the group {} {when} failed (exit {}{said}); the cluster \
                     is left as the command left it",
                    g.name, r.status
                ),
            );
        }
        if !add {
            xassert(fx, MEMBER_DECL.0, MEMBER_DECL.1, MEMBER_DECL.2);
        }
    }
    Ok(())
}

/// Read a `J=` target when the schedule is read, as `K=`'s ([`targets::read`]).
pub(super) fn read(fx: &mut F<'_>, ctx: &Ctx, t: &Target) -> Option<Target> {
    targets::read(fx, ctx, 'J', t)
}
