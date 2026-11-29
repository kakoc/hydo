//! What a schedule names, checked against what the image has (no silent passes, 2026-11-07).
//!
//! Until this check a guest token that named a service, a link, a fake, a knob or a fault kind
//! the image does not have was ignored: the controller logged "K: no service kafka, ignored" in
//! the guest's log and the run went on as the clean run, with its verdict and its fingerprint. A
//! typo in a hand-written schedule (`K=primry@5+2`) or an exploration of another system's fault
//! space (the libSQL onboarding's friction item 6 and 7) then tested nothing and said OK.
//!
//! [`check`] refuses such a schedule before any VM starts, with a message that names what the
//! token names and what the image has. It is called by `run_cfg`, so every path that drives a
//! schedule on an agent image refuses it: `hydo run`, `hydo repro`, `hydo explain`'s neighbours,
//! `hydo explore --schedule` and the explorer's own runs (`AgentEngine::check` before the
//! engine starts, the explorer's worker before its run). A schedule that names only what the
//! image has is driven exactly as before: the check adds no command, so no recorded control
//! transcript or fingerprint moves (`tests/names.rs` checks every recorded schedule of
//! `hydo/onboard/recorded.json` against its image's manifest).
//!
//! What a token may name:
//!
//! - `K=`, `P=`, `X=`: a service, a list of services, or a selector over a group of the
//!   manifest's `groups:` (M195): the group exists, has enough members for the selector, and
//!   `primary` needs the group's `primary:` command. The timed pause `P=<target>@<at>~<off>:<dur>`
//!   may also name `workload`, the workload's own process tree (Milestone 216); the pause by
//!   steps may not, because the workload does not run between steps.
//! - `N=`, `O=`: a service, or a link `a-b` / `a-*` between services with `addr:`; the image needs
//!   `network` or `oneway` in `faults:` (else it has no `tc`, and the fault was skipped); a
//!   service's own fault acts on its `port:`, so the service needs one. A partition (`a,b/c`) or
//!   a group's shape (`<group>.halves`) cuts links: every service it names has `addr:`, the
//!   group exists and is large enough for the shape, and `primary` needs the group's
//!   `primary:` command.
//! - `F=`: the image has `freeze` in `faults:`; the frozen service is a service, its peer a
//!   service or `workload`.
//! - `H=`: a fake or proxy (`fakes:`/`proxies:`), or one of its routes as `<name>.<route>`.
//! - `G=`: a service with `storage:` (M183), or since Milestone 245 a list of them or a group's
//!   selector whose every member has `storage:`; `L=`: a service whose `storage:` has its own
//!   file system (`size_mib:`). The controller would otherwise log "has no storage, ignored".
//! - `A=`: the action's service (`kill-`, `stop-`, `cont-`). The event is an assertion id that
//!   only the running program declares, so it cannot be checked before the run.
//! - `W=`: a test composer plan (`test:` or the `hydo/` folder).
//! - `B=`: `buggify: true`.
//! - `Q=`: a knob `Q` of the manifest (the bug benchmark's order-service concurrency); no agent
//!   image reads it otherwise (the shell-era stack client did).
//! - `W=`, `B=`, `F=`, `H=` without their feature: a knob of that letter, if the manifest has one
//!   (the controller hands such a letter to the knobs).
//! - any other letter: a knob of the manifest's `knobs:`.
//!
//! `C=` and `T=` name nothing.

use crate::plan::Plan;

/// The name a timed pause (`P=<target>@<at>~<off>:<dur>`) gives the workload's own process tree
/// (Milestone 216).
pub const WORKLOAD: &str = "workload";
use hydo_schedule::{GuestToken, NetTarget, Pause, ReactAction, Schedule, Selector, Shape, Target};

/// Refuse a schedule whose guest tokens name what `plan`'s image does not have. The error is
/// one message for people.
pub fn check(plan: &Plan, s: &Schedule) -> Result<(), String> {
    for t in &s.guest {
        check_token(plan, t)?;
    }
    Ok(())
}

fn list(v: impl Iterator<Item = String>) -> String {
    let v: Vec<String> = v.collect();
    if v.is_empty() {
        "none".into()
    } else {
        v.join(", ")
    }
}

fn services(plan: &Plan) -> String {
    list(plan.services.iter().map(|s| s.name.clone()))
}

fn service(plan: &Plan, t: &GuestToken, svc: &str) -> Result<(), String> {
    if plan.service(svc).is_some() {
        return Ok(());
    }
    Err(format!(
        "{t} names the service {svc}, which this image does not have (its services: {})",
        services(plan)
    ))
}

fn groups(plan: &Plan) -> String {
    list(plan.groups.iter().map(|g| g.name.clone()))
}

/// The members of a group the token names (M195).
fn group<'a>(plan: &'a Plan, t: &GuestToken, g: &str) -> Result<&'a [String], String> {
    match plan.group(g) {
        Some(v) => Ok(&v.services),
        None => Err(format!(
            "{t} names the group {g}, which this image's manifest does not have (its groups: {})",
            groups(plan)
        )),
    }
}

fn has_primary(plan: &Plan, t: &GuestToken, g: &str) -> Result<(), String> {
    if plan.group(g).is_some_and(|v| !v.primary.is_empty()) {
        return Ok(());
    }
    Err(format!(
        "{t} names the primary of the group {g}, which has no primary: command in the manifest \
         (a command that prints the current primary's service name)"
    ))
}

/// A K=, P= or X= target (M195: a list or a group's selector too).
fn target(plan: &Plan, t: &GuestToken, target: &Target) -> Result<(), String> {
    match target {
        Target::Service(s) => service(plan, t, s),
        Target::List(l) => l.iter().try_for_each(|s| service(plan, t, s)),
        Target::Group { group: g, sel } => {
            let members = group(plan, t, g)?;
            if *sel == Selector::Primary {
                return has_primary(plan, t, g);
            }
            if sel.pick(members).is_none() {
                return Err(format!(
                    "{t}: the group {g} has {} members, too few for {}",
                    members.len(),
                    sel.word()
                ));
            }
            Ok(())
        }
    }
}

fn net_target(plan: &Plan, t: &GuestToken, target: &NetTarget) -> Result<(), String> {
    let has_tc = !plan.layout.tc.is_empty();
    if !has_tc {
        return Err(format!(
            "{t} is a network fault, and this image has none: its manifest's faults: lists \
             neither network nor oneway (add them and build the image again)"
        ));
    }
    let addr = |s: &str| plan.service(s).map(|v| !v.addr.is_empty());
    let with_addr = || {
        list(
            plan.services
                .iter()
                .filter(|s| !s.addr.is_empty())
                .map(|s| s.name.clone()),
        )
    };
    let linked = |x: &str| -> Result<(), String> {
        match addr(x) {
            None => service(plan, t, x),
            Some(false) => Err(format!(
                "{t} cuts the links of the service {x}, which has no addr: (services with \
                 addr:: {})",
                with_addr()
            )),
            Some(true) => Ok(()),
        }
    };
    match target {
        NetTarget::Partition(c) => c.iter().flatten().try_for_each(|x| linked(x)),
        NetTarget::Shape { group: g, shape } => {
            let members = group(plan, t, g)?;
            members.iter().try_for_each(|x| linked(x))?;
            if members.len() < shape.min_members() {
                return Err(format!(
                    "{t}: the group {g} has {} members, and {} needs at least {}",
                    members.len(),
                    shape.word(),
                    shape.min_members()
                ));
            }
            if *shape == Shape::Primary {
                return has_primary(plan, t, g);
            }
            Ok(())
        }
        NetTarget::Service(s) => {
            service(plan, t, s)?;
            let v = plan.service(s).expect("checked above");
            if v.port.is_empty() {
                return Err(format!(
                    "{t} acts on the port of the service {s}, which has no port: in the \
                     manifest (give it port:, or name a link a-b between services with addr:)"
                ));
            }
            Ok(())
        }
        NetTarget::Link(a, b) => {
            for x in [a, b] {
                match addr(x) {
                    None => service(plan, t, x)?,
                    Some(false) => {
                        return Err(format!(
                            "{t} names a link of the service {x}, which has no addr: (services \
                             with addr:: {})",
                            with_addr()
                        ))
                    }
                    Some(true) => {}
                }
            }
            if a == b {
                return Err(format!("{t}: a link joins two different services"));
            }
            Ok(())
        }
        NetTarget::LinkAll(a) => {
            match addr(a) {
                None => service(plan, t, a)?,
                Some(false) => {
                    return Err(format!(
                        "{t} names the links of the service {a}, which has no addr: (services \
                         with addr:: {})",
                        with_addr()
                    ))
                }
                Some(true) => {}
            }
            if !plan
                .services
                .iter()
                .any(|s| s.name != *a && !s.addr.is_empty())
            {
                return Err(format!(
                    "{t}: the service {a} has no other service with addr: to be linked to"
                ));
            }
            Ok(())
        }
    }
}

fn check_token(plan: &Plan, t: &GuestToken) -> Result<(), String> {
    // A letter the controller has no feature of the image for goes to the manifest's knobs
    // (set_knob's last branch), where a knob of that letter takes it: the bug benchmark's
    // manifest declares Q (the order service's concurrency) as a knob.
    let knob = plan.knob(&t.letter().to_string()).is_some();
    match t {
        GuestToken::Compose(_) if !plan.composed() && knob => return Ok(()),
        GuestToken::Buggify(_) if !plan.buggify && knob => return Ok(()),
        GuestToken::Freeze(_) if !plan.freeze && knob => return Ok(()),
        GuestToken::Protocol(_) if plan.world.is_none() && knob => return Ok(()),
        GuestToken::Concurrency { .. } if knob => return Ok(()),
        _ => {}
    }
    match t {
        GuestToken::Pause(Pause::Timer { target: x, .. }) => match x {
            Target::Service(s) if s == WORKLOAD => Ok(()),
            Target::List(l) if l.iter().any(|s| s == WORKLOAD) => l
                .iter()
                .filter(|s| *s != WORKLOAD)
                .try_for_each(|s| service(plan, t, s)),
            _ => target(plan, t, x),
        },
        GuestToken::Pause(Pause::Steps { target: x, .. })
            if matches!(x, Target::Service(s) if s == WORKLOAD)
                || matches!(x, Target::List(l) if l.iter().any(|s| s == WORKLOAD)) =>
        {
            Err(format!(
                "{t} pauses the workload between steps, where it does not run; pause it inside \
                 a step with the timed form P=workload@<at>~<off ms>:<dur ms>"
            ))
        }
        GuestToken::Kill { target: x, .. }
        | GuestToken::TimedKill { target: x, .. }
        | GuestToken::Pause(Pause::Steps { target: x, .. }) => target(plan, t, x),
        // Milestone 401: a change of a cluster's members needs a group with remove: (and add:
        // for +back) that each member it can name belongs to
        GuestToken::Member { target: x, back, .. } => {
            target(plan, t, x)?;
            let with_remove = || {
                list(
                    plan.groups
                        .iter()
                        .filter(|g| !g.remove.is_empty())
                        .map(|g| g.name.clone()),
                )
            };
            // the group each member's change runs in (schedule/members.rs, group_of)
            let mut groups: Vec<&crate::plan::PlanGroup> = Vec::new();
            match x {
                Target::Group { group, .. } => groups.extend(plan.group(group)),
                x => {
                    for s in x.named() {
                        match plan
                            .groups
                            .iter()
                            .find(|g| !g.remove.is_empty() && g.services.iter().any(|m| m == s))
                        {
                            Some(g) => groups.push(g),
                            None => {
                                return Err(format!(
                                    "{t} removes {s} from its cluster, and no group with \
                                     remove: has it as a member (groups with remove:: {})",
                                    with_remove()
                                ))
                            }
                        }
                    }
                }
            }
            for g in groups {
                if g.remove.is_empty() {
                    return Err(format!(
                        "{t} removes a member of the group {}, which has no remove: command \
                         (groups with remove:: {})",
                        g.name,
                        with_remove()
                    ));
                }
                if back.is_some() && g.add.is_empty() {
                    return Err(format!(
                        "{t} adds a member of the group {} again, which has no add: command \
                         (write J=<member>@<at> without +<back>, or give the group add:)",
                        g.name
                    ));
                }
            }
            Ok(())
        }
        GuestToken::Net { target, .. } | GuestToken::OneWay { target, .. } => {
            net_target(plan, t, target)
        }
        // Milestone 393: a timed cut of one service's bridge port
        GuestToken::LinkCut { svc, .. } => {
            service(plan, t, svc)?;
            if plan.bridge {
                return Ok(());
            }
            Err(format!(
                "{t} cuts the network link of {svc}, and this image's services share one \
                 network (a cut of one service's link needs network: bridge)"
            ))
        }
        GuestToken::Cut(_) | GuestToken::Clock { .. } | GuestToken::ClockTo { .. } => Ok(()),
        // Milestone 372: one service's own clock needs `clock: own`, which starts the service
        // under hydo-clock
        GuestToken::ServiceClock { svc, .. } => {
            service(plan, t, svc)?;
            if plan.service(svc).is_some_and(|s| s.own_clock) {
                return Ok(());
            }
            Err(format!(
                "{t} moves the clock of the service {svc}, which has no clock: own in the \
                 manifest (services with clock: own: {})",
                list(
                    plan.services
                        .iter()
                        .filter(|s| s.own_clock)
                        .map(|s| s.name.clone())
                )
            ))
        }
        GuestToken::Corrupt { target: x, .. } => {
            // Milestone 245: a list or a group's selector too; every service it can name has
            // storage: (a group's every member, since the selector picks among them)
            target(plan, t, x)?;
            let svcs: Vec<String> = match x {
                Target::Group { group, .. } => plan
                    .group(group)
                    .map(|g| g.services.clone())
                    .unwrap_or_default(),
                x => x.named().iter().map(|s| s.to_string()).collect(),
            };
            for svc in &svcs {
                if plan.storage_of(svc).is_none() {
                    return Err(format!(
                        "{t} corrupts the storage of the service {svc}, which has no storage: in \
                         the manifest (services with storage:: {})",
                        list(plan.storage.iter().map(|s| s.svc.clone()))
                    ));
                }
            }
            Ok(())
        }
        GuestToken::PowerLoss { svc, .. } => {
            service(plan, t, svc)?;
            if plan.storage_of(svc).is_some_and(|s| s.part.is_some()) {
                return Ok(());
            }
            Err(format!(
                "{t} is a power loss of the service {svc}, whose storage: has no file system of \
                 its own (give it storage: {{dir:, size_mib:}}; services with one: {})",
                list(
                    plan.storage
                        .iter()
                        .filter(|s| s.part.is_some())
                        .map(|s| s.svc.clone())
                )
            ))
        }
        // Milestone 238: the services of an upgrade have versions:, and the version is one of
        // each service's (a group's selector picks among its members when the run starts)
        GuestToken::Upgrade(u) => {
            target(plan, t, &u.target)?;
            let svcs: Vec<String> = match &u.target {
                Target::Group { group, .. } => plan
                    .group(group)
                    .map(|g| g.services.clone())
                    .unwrap_or_default(),
                x => x.named().iter().map(|s| s.to_string()).collect(),
            };
            for s in &svcs {
                let Some(sv) = plan.service(s) else { continue };
                if !sv.has_versions() {
                    return Err(format!(
                        "{t} switches {s} to another version, and {s} has no versions: in the \
                         manifest (services with versions:: {})",
                        list(
                            plan.services
                                .iter()
                                .filter(|x| x.has_versions())
                                .map(|x| x.name.clone())
                        )
                    ));
                }
                if !sv.version_names().contains(&u.version.as_str()) {
                    return Err(format!(
                        "{t} names the version {}, which {s} does not have (its versions: {})",
                        u.version,
                        sv.version_names().join(", ")
                    ));
                }
            }
            Ok(())
        }
        GuestToken::Freeze(f) => {
            if !plan.freeze {
                return Err(format!(
                    "{t} is a freeze, and this image has none: its manifest's faults: does not \
                     list freeze (add it and build the image again)"
                ));
            }
            service(plan, t, &f.svc)?;
            if f.peer != "workload" && plan.service(&f.peer).is_none() {
                return Err(format!(
                    "{t} names the peer {}, which is neither a service of this image nor \
                     workload (its services: {})",
                    f.peer,
                    services(plan)
                ));
            }
            Ok(())
        }
        GuestToken::Protocol(h) => match &plan.world {
            None => Err(format!(
                "{t} is a protocol fault, and this image has no fakes: or proxies: to put it on"
            )),
            Some(w) if w.targets.contains(&h.target) => Ok(()),
            Some(w) => Err(format!(
                "{t} names {}, which is not a fake, a proxy or one of their routes in this \
                 image (it has: {})",
                h.target,
                list(w.targets.iter().cloned())
            )),
        },
        GuestToken::React(r) => match &r.action {
            ReactAction::Cut
            | ReactAction::Clock(_)
            | ReactAction::StopThreads(..)
            | ReactAction::KillProcs(_) => Ok(()),
            // Milestone 296: the workload's own tree
            ReactAction::Stop(svc, _) if svc == WORKLOAD => Ok(()),
            ReactAction::Kill(svc)
            | ReactAction::KillNow(svc)
            | ReactAction::Term(svc)
            | ReactAction::Stop(svc, _)
            | ReactAction::Cont(svc) => service(plan, t, svc),
            // Milestone 355: one service's power loss needs its own file system, as L= does
            ReactAction::PowerLoss(svc) => {
                service(plan, t, svc)?;
                if plan.storage_of(svc).is_some_and(|s| s.part.is_some()) {
                    return Ok(());
                }
                Err(format!(
                    "{t} cuts the power of the service {svc}, whose storage: has no file system \
                     of its own (give it storage: {{dir:, size_mib:}}; services with one: {})",
                    list(
                        plan.storage
                            .iter()
                            .filter(|s| s.part.is_some())
                            .map(|s| s.svc.clone())
                    )
                ))
            }
        },
        // Milestone 258: a walk needs a workload that walks
        GuestToken::Walk(_) if plan.walk => Ok(()),
        GuestToken::Walk(_) => Err(format!(
            "{t} is a walk through the pages, and this image's workload is not one (browser.explore \
             in the manifest)"
        )),
        GuestToken::Compose(_) => {
            if plan.composed() {
                Ok(())
            } else if plan.compose.is_some() {
                Err(format!(
                    "{t} is a test composer composition, and this image's plan has no test \
                     composer commands (only checks or regressions; its workload is the \
                     manifest's workload.run)"
                ))
            } else {
                Err(format!(
                    "{t} is a test composer composition, and this image has no test composer \
                     plan (test: or a hydo/ folder)"
                ))
            }
        }
        GuestToken::Buggify(_) => {
            if plan.buggify {
                Ok(())
            } else {
                Err(format!(
                    "{t} sets BUGGIFY, and this image's manifest does not say buggify: true"
                ))
            }
        }
        GuestToken::Concurrency { .. } => Err(format!(
            "{t}: Q= is read by no agent image unless its manifest has a knob Q (the shell-era \
             stack client read it); the workload's own commands decide how many requests run \
             at once"
        )),
        GuestToken::Knob { letter, .. } => {
            if plan.knob(&letter.to_string()).is_some() {
                Ok(())
            } else {
                Err(format!(
                    "{t} sets the knob {letter}, which this image's manifest does not have \
                     (its knobs: {})",
                    list(plan.knobs.iter().map(|k| k.token.clone()))
                ))
            }
        }
    }
}

/// The step a token's fault starts at (None for a token without one: `B=`, `W=`, `Q=`, knobs).
fn start_step(t: &GuestToken) -> Option<u64> {
    match t {
        GuestToken::Kill { at, .. }
        | GuestToken::Member { at, .. }
        | GuestToken::TimedKill { at, .. }
        | GuestToken::Pause(Pause::Steps { at, .. })
        | GuestToken::Pause(Pause::Timer { at, .. })
        | GuestToken::Cut(at)
        | GuestToken::Clock { at, .. }
        | GuestToken::ClockTo { at, .. }
        | GuestToken::ServiceClock { at, .. }
        | GuestToken::Corrupt { at, .. }
        | GuestToken::LinkCut { at, .. }
        | GuestToken::PowerLoss { at, .. } => Some(*at),
        GuestToken::Net { from, .. } | GuestToken::OneWay { from, .. } => Some(*from),
        GuestToken::Protocol(h) => Some(h.from),
        GuestToken::Freeze(f) => Some(f.step),
        GuestToken::React(r) => Some(r.at),
        _ => None,
    }
}

/// Faults that start after the workload's last step (a warning, not a refusal): the controller
/// drops every fault point beyond `workload.steps` (with test commands: the rounds), so such a
/// token does nothing and the run is the run without it. A fault at the last step itself runs
/// after the workload's last request, before the heal and the checks, which is a fault of its
/// own (a power cut after the last acknowledgement), so it is not warned about. One sentence
/// per token.
pub fn step_warnings(plan: &Plan, s: &Schedule) -> Vec<String> {
    let steps = u64::try_from(plan.steps).unwrap_or(0);
    s.guest
        .iter()
        .filter_map(|t| {
            let at = start_step(t)?;
            (at > steps).then(|| {
                format!(
                    "{t} starts at step {at}, after the workload's last step ({steps}): it does \
                     nothing, and the run is the run without it"
                )
            })
        })
        .collect()
}
