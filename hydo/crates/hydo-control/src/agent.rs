//! Agent images on the engine interface (docs/design/guest-control.md step C1; M126).
//!
//! [`AgentEngine`] wraps an engine (hvx or hvm) for an image whose `/etc/hydo/control` says
//! `agent <proto>` and implements the same [`Engine`]/[`Worker`] traits, so the explorer's pool,
//! re-runs, shrinking and reports and the `hydo` command drive agent images without knowing:
//!
//! - [`Engine::start`] boots under control ([`ControlledEngine::start_controlled`]) with the boot
//!   conversation of `ScheduleController::boot` (the host takes S0 and S1), then serves;
//! - [`Worker::run`] runs a schedule from S1 with [`ControlledWorker::run_controlled`] and the run
//!   conversation (and after a power cut the recovery conversation, in the same engine run);
//! - [`Engine::one`] is the fresh-boot run (`--control boot one`).
//!
//! What a run leaves in the engine's output directory, next to the shell images' files:
//! `<tag>.log` and `<tag>.recovery.log` are the run's report (the lines the shell init prints on
//! the console: assertion records, the acknowledged ids, the verdict, and the `hydo-ob:` notes),
//! so every reader of a shell image's consoles reads an agent run the same way; the engine's own
//! consoles (the agent's framed lines) are kept as `<tag>.agent.log` and `<tag>.recovery.agent.log`;
//! the control transcripts are `<tag>.control.jsonl` and `<tag>.control.recovery.jsonl` (a
//! fresh-boot run: `control.boot.jsonl`, `control.jsonl`, `control.recovery.jsonl`). The RESULT
//! line gains `ctl=<hash16>` ([`crate::drive::Ran::ctl`]) before `verdict=`.
//!
//! The cadence: an agent image's run is under control from its first instruction, and the host
//! sees the guest only at stops, so the engine must stop often enough for the conversation (each
//! command waits for the next stop). A schedule without `rb=` runs at [`default_cadence`] (hvx
//! `rb=16`, hvm `rb=64`), and a worker boots at that cadence too, because a snapshot and its
//! continuations must use one cadence (M43, M118); another `rb=` is refused.

use crate::drive::{self, Booted, DriveError, Policy, Ran, RunFrom};
use crate::lockstep_link::LockstepLink;
use crate::plan::Plan;
use crate::runner::{Finished, RunError, RunOpts};
use crate::seams::Unsupported;
use crate::transcript::Transcript;
use hydo_engine::lockstep::{Driver, Lockstep};
use hydo_engine::{
    BootSpec, ControlledEngine, ControlledWorker, Engine, EngineError, EngineKind, OneRun,
    RunResult, Worker,
};
use hydo_schedule::{HostToken, Schedule};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// The cadence of an agent image's runs without `rb=`: hvx stops after at most 16 events
/// (M121's boot check), hvm every 64 exits.
pub fn default_cadence(kind: EngineKind) -> u64 {
    match kind {
        EngineKind::Hvx => 16,
        EngineKind::Hvm => 64,
        EngineKind::Kvm => 64,
    }
}

/// The schedule with the cadence (`rb=`) in its host part, and the engine's form of it (the host
/// part and the guest part `run`: the controller types the guest tokens' commands itself).
pub fn engine_schedule(s: &Schedule, cadence: u64) -> Result<(Schedule, Schedule), String> {
    let mut full = s.clone();
    match s.host_token("rb") {
        None => {
            // before any branch point (`br=`): rb= is the run's own token
            let at = full.main_host().len();
            full.host.insert(at, HostToken::Rb(cadence))
        }
        Some(HostToken::Rb(n)) if *n == cadence => {}
        Some(t) => {
            return Err(format!(
                "an agent image runs at rb={cadence} (its worker boots at that cadence, and a \
                 snapshot and its continuations use one cadence); {t} is not supported yet"
            ))
        }
    }
    // the branch points (`br=`) are the host controller's: the runner sends TIME at each
    let eng = Schedule {
        host: full.main_host().to_vec(),
        guest: Vec::new(),
    };
    Ok((full, eng))
}

/// Milestone 449: the line that says why a run goes on after its engine printed a SPIN. The run
/// again in the rewind mode takes several times as long as the first, and before, nothing said
/// that it ran.
fn say_rewind_again(tag: &str) {
    eprintln!(
        "hydo: {tag}: the run ended at a counter loop (SPIN); running it again in the engine's \
         rewind mode, which takes several times as long"
    );
}

/// The schedule to run again in the engine's rewind mode (M130; the KVM engine's since M161), or
/// None: a run on hvm or kvm whose verdict is a SPIN at a counter loop
/// ([`hydo_engine::SPIN_COUNTER_WORDS`]) and whose schedule has no `spin=rewind`.
///
/// Milestone 449: a SPIN at which the engine proved no loop ([`hydo_engine::SPIN_WORDS`])
/// is not run again. The rewind mode resolves only counter loops, and the plain mode stops at a
/// counter loop at once with its own words, so such a run would end the same way, several times
/// slower. Wiki.js's exploration on the Mac ran such a schedule again for 11 minutes at 100 % of
/// a CPU, after the engine had printed its SPIN. hvmx re-runs a shell image's SPIN run in the
/// rewind mode itself (`HVM_SPIN_REWIND=auto`, M57), but under lock-step control it cannot: the
/// host's conversation has happened. So the host does it: the same schedule with `spin=rewind`,
/// a new conversation from S1 (or a new fresh boot), whose stops, sends and verdict are a pure
/// function of that schedule; the plain run is not reported, as with RUN. A counter loop that
/// only the rewind mode resolves (ledger-spin) then runs to its verdict. The KVM engine ends a
/// run at once as a SPIN when it proves a counter loop outside the rewind mode, so its runs take
/// the same way (M161). `HVM_SPIN_REWIND=0` turns it off for both engines, as for hvmx
/// (`enabled`: `hydo_config::run::Control::spin_rewind`).
pub fn rewind_again(
    kind: EngineKind,
    r: &RunResult,
    s: &Schedule,
    enabled: bool,
) -> Option<Schedule> {
    if !enabled
        || !matches!(kind, EngineKind::Hvm | EngineKind::Kvm)
        || !r.verdict.starts_with("ERROR")
        || !r
            .verdict
            .contains(&format!(": {}", hydo_engine::SPIN_COUNTER_WORDS))
        || s.host_token("spin").is_some()
    {
        return None;
    }
    let mut again = s.clone();
    again.host.push(HostToken::SpinRewind);
    Some(again)
}

/// Milestone 514 (tentative number): the schedule to run again with the loop clock, or None: a
/// run on hvm or kvm whose verdict is a SPIN at loops of user code whose addresses the engine
/// named ([`hydo_engine::spin_loops_at`]), when the schedule's `loop=` lacks one of them and has
/// room for it ([`hydo_schedule::LOOP_MAX`]). The run again counts the arrivals at the addresses
/// from the start of its conversation, so it is a pure function of the new schedule, as any run
/// is. Milestone 517 (tentative number): the engine's loop search names every loop of a run at
/// once, and the addresses go into `loop=` in their order ([`loops_with`]).
pub fn loop_again(
    kind: EngineKind,
    r: &RunResult,
    s: &Schedule,
    enabled: bool,
) -> Option<Schedule> {
    if !enabled
        || !matches!(kind, EngineKind::Hvm | EngineKind::Kvm)
        || !r.verdict.starts_with("ERROR")
    {
        return None;
    }
    let have = loops_of(s);
    let all = loops_with(&have, &hydo_engine::spin_loops_at(&r.verdict))?;
    Some(with_loops(s, &all))
}

/// Milestone 517 (tentative number): `have` with the addresses of `found` that it lacks, as far
/// as there is room ([`hydo_schedule::LOOP_MAX`]), in the order of their addresses; None when
/// nothing new fits. The engines count at the addresses as a set, so the order is only the
/// printed schedule's.
pub fn loops_with(have: &[u64], found: &[u64]) -> Option<Vec<u64>> {
    let mut all = have.to_vec();
    for &a in found {
        if !all.contains(&a) && all.len() < hydo_schedule::LOOP_MAX {
            all.push(a);
        }
    }
    if all.len() == have.len() {
        return None;
    }
    all.sort_unstable();
    all.dedup();
    Some(all)
}

/// The addresses of `loop=` in `s` (Milestone 514, tentative number).
pub fn loops_of(s: &Schedule) -> Vec<u64> {
    match s.host_token("loop") {
        Some(HostToken::Loop(l)) => l.clone(),
        _ => Vec::new(),
    }
}

/// `s` with `loop=` set to `at` (none: without it). The token goes before any branch point.
pub fn with_loops(s: &Schedule, at: &[u64]) -> Schedule {
    let mut out = s.clone();
    out.host.retain(|t| !matches!(t, HostToken::Loop(_)));
    if !at.is_empty() {
        let i = out.main_host().len();
        out.host.insert(i, HostToken::Loop(at.to_vec()));
    }
    out
}

/// Milestone 524 (tentative number): the loops in `loop=` of the run that `hydo run` reported,
/// from its engine output: the schedule of its last note that it ran the schedule again
/// ([`AgentEngine::one_with`]). None: it ran no schedule again with `loop=`. The run's record
/// keeps the schedule with them, so that a replay on another host counts at the same addresses.
pub fn ran_again_loops(output: &str) -> Option<Vec<u64>> {
    let line = output
        .lines()
        .rfind(|l| l.starts_with("hydo: the run ended as SPIN; ran it again"))?;
    let text = line.rsplit_once(" (")?.1.strip_suffix(')')?;
    let l = loops_of(&Schedule::parse(text).ok()?);
    (!l.is_empty()).then_some(l)
}

/// Milestone 517 (tentative number): the loops that the verdict of a worker's run names
/// ([`hydo_engine::spin_loops_at`]) and the worker's boot (`booted`, its `loop=`) did not count
/// at, in the order named. Milestone 524 (tentative number): the worker boots again with them
/// and runs the schedule again from S1 ([`AgentWorker::run_with`]).
fn new_loops_of(r: &RunResult, booted: &[u64]) -> Vec<u64> {
    if !r.verdict.starts_with("ERROR") {
        return Vec::new();
    }
    hydo_engine::spin_loops_at(&r.verdict)
        .into_iter()
        .filter(|a| !booted.contains(a))
        .collect()
}

/// Milestone 517 (tentative number): the files of a fresh boot's run in `from` (`hydo run`'s
/// names: the tag `one`, no prefix) moved into `to` under the names of a worker's run `tag`
/// (`<tag>.` before each). The inverse of [`move_run_as_one`]. Returns how many entries moved.
pub fn move_one_as_run(from: &Path, tag: &str, to: &Path) -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(from) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let rest = name.strip_prefix("one.").unwrap_or(&name);
            let d = to.join(format!("{tag}.{rest}"));
            let _ = std::fs::remove_dir_all(&d);
            let _ = std::fs::remove_file(&d);
            if std::fs::rename(e.path(), &d).is_ok() {
                n += 1;
            }
        }
    }
    n
}

/// The `guest:` section of the manifest an image carries (`guest.ram_mib`, `guest.cpu`,
/// `guest.cpu_cache`), read as the host controller reads the manifest: with the test composer's
/// plan meta (`/etc/hydo/compose.json`) and the image's parameter values. Every path that boots
/// an image takes its engine options from here or from [`guest_of_embedded`], so that a worker
/// pool and a fresh boot boot the same guest (M207: hydo-bench read a composed plan's manifest
/// without its meta, the reading failed, and its pools booted without the CPUID cache leaves).
/// An image without a manifest gives the defaults; a manifest that cannot be read is an error.
pub fn image_guest(image: &Path) -> Result<hydo_manifest::Guest, String> {
    let Ok(text) = hydo_engine::image::embedded_manifest(image) else {
        return Ok(hydo_manifest::Guest::from_value(&serde_json::Value::Null));
    };
    let compose = hydo_engine::image::embedded_compose(image);
    let params = hydo_engine::image::embedded_file(image, "etc/hydo/params")
        .map(|t| hydo_manifest::parse_params_file(&t))
        .unwrap_or_default();
    let mut g = guest_of_embedded(&text, compose.as_deref(), &params)
        .map_err(|e| format!("{}: /etc/hydo/hydo.yaml: {e}", image.display()))?;
    // Milestone 519 (tentative number): an arm64 build leaves `guest.cpu: v3` out
    // (`hydo_manifest::validate::drop_x86_cpu`), but the image carries the manifest as written;
    // a Mac image (an arm64 initramfs) runs at the one CPU level the Mac engine has
    if g.cpu == "v3" && image.to_string_lossy().ends_with(".cpio.gz") {
        g.cpu = "v2".into();
    }
    Ok(g)
}

/// [`image_guest`] from the image's files: the manifest text, its plan meta and its parameter
/// values.
pub fn guest_of_embedded(
    text: &str,
    compose: Option<&str>,
    params: &[(String, String)],
) -> Result<hydo_manifest::Guest, String> {
    let meta: Option<serde_json::Value> = match compose {
        None => None,
        Some(c) => {
            Some(serde_json::from_str(c).map_err(|e| format!("etc/hydo/compose.json: {e}"))?)
        }
    };
    let m =
        hydo_manifest::from_embedded_params(text, meta.as_ref(), params).map_err(|e| e.message)?;
    Ok(hydo_manifest::Guest::from_value(&m.data))
}

/// Why the KVM engine cannot run the services of `clock: own` of an image whose record names the
/// guest kernel variant `variant` (Milestone 379, `docs/design/service-clocks.md`). hydo-clock
/// installs a seccomp filter, and of the KVM engine's guest kernels only the ones for containers
/// have seccomp filters (`guest.kernel: containers`); `hydo build` gives such an image the build
/// of hydo-clock that reaches the traced memory without `process_vm_readv`, which no KVM kernel
/// has. None: the image runs.
pub fn kvm_own_clock_refusal(plan: &Plan, variant: Option<&str>) -> Option<String> {
    if variant == Some(hydo_image::kernels::CONTAINERS) {
        return None;
    }
    let own: Vec<&str> = plan
        .services
        .iter()
        .filter(|s| s.own_clock)
        .map(|s| s.name.as_str())
        .collect();
    (!own.is_empty()).then(|| {
        format!(
            "services: {}: clock: own on the KVM engine needs guest.kernel: containers, whose \
             guest kernels have the seccomp filters that hydo-clock installs; add `kernel: \
             containers` under guest: and build the image again, or run it on hvx",
            own.join(", ")
        )
    })
}

/// The core plan of an agent image's manifest (`/etc/hydo/hydo.yaml`); a manifest that needs a
/// wave-3 feature is refused with its seam.
pub fn plan_of_image(image: &Path) -> Result<Plan, Unsupported> {
    let text = hydo_engine::image::embedded_manifest(image)
        .map_err(|e| Unsupported::other(format!("{}: {e}", image.display())))?;
    let compose = hydo_engine::image::embedded_compose(image);
    // a manifest with params: is the image's only with the values it was built with (M128)
    let params = hydo_engine::image::embedded_file(image, "etc/hydo/params")
        .map(|t| hydo_manifest::parse_params_file(&t))
        .unwrap_or_default();
    let mut plan =
        plan_of_embedded_params(&text, compose.as_deref(), &params).map_err(|e| Unsupported {
            what: format!("{}: {}", image.display(), e.what),
            ..e
        })?;
    // From the fingerprint epoch 4 (M269) the compositions that a `W=@<key>` names are beside the
    // image, with the saved regressions, not in its /etc/hydo/compose.saved/.
    if let Some(cp) = plan.compose.as_mut() {
        if !hydo_engine::image::image_defaults(image)
            .1
            .regressions_in_image
        {
            let regs = hydo_image::read_regressions(image)
                .map_err(Unsupported::other)?
                .unwrap_or_default();
            cp.saved = crate::schedule::composer::saved_of(&regs);
        }
    }
    // Milestone 334: the filmstrip and the traces of a walk come from the image's own walker; an
    // image built before this milestone has the walker before them, and its runs copy what they
    // copied (its fingerprint epoch cannot say: an epoch-5 image may have either walker)
    if plan.walk {
        plan.film =
            hydo_engine::image::embedded_file(image, hydo_manifest::browser::FILM_MARK).is_ok();
    }
    // Milestone 283: without `guest.cgroup2` the image's epoch decides (the mount from epoch 4)
    if plan.cgroup2.is_none() {
        plan.cgroup2 = Some(hydo_engine::image::image_defaults(image).1.cgroup2);
    }
    // Milestone 348: without `guest.path` the image's epoch decides (a PATH from epoch 6)
    if plan.path.is_none() {
        plan.path = Some(hydo_engine::image::image_defaults(image).1.command_path);
    }
    // Milestone 353: without `guest.outcomes_after_cut` the image's epoch decides (the first
    // boot's outcomes carried into a recovery boot from epoch 6)
    if plan.outcomes_after_cut.is_none() {
        plan.outcomes_after_cut = Some(
            hydo_engine::image::image_defaults(image)
                .1
                .outcomes_after_cut,
        );
    }
    // Milestone 528 (tentative number): the names of the run's folder that a power cut carries
    // (written by `hydo build` only when there are some and `guest.files_after_cut` is on)
    plan.carry = hydo_engine::image::embedded_file(image, hydo_image::CARRY_PATH)
        .map(|t| hydo_manifest::carry::parse_file(&t))
        .unwrap_or_default();
    // Milestone 428: without `guest.violation_logs` the image's epoch decides (from epoch 8)
    if plan.violation_logs.is_none() {
        plan.violation_logs = Some(hydo_engine::image::image_defaults(image).1.violation_logs);
    }
    // Milestone 431: without `guest.ready_as_user` the image's epoch decides (from epoch 8)
    if plan.ready_as_user.is_none() {
        plan.ready_as_user = Some(hydo_engine::image::image_defaults(image).1.ready_as_user);
    }
    // Milestone 488 (tentative number): without `guest.service_hostnames` the image's epoch
    // decides (from epoch 9)
    if plan.service_hostnames.is_none() {
        plan.service_hostnames = Some(
            hydo_engine::image::image_defaults(image)
                .1
                .service_hostnames,
        );
    }
    // Milestone 512 (tentative number): without `guest.container_sysctls` the image's epoch
    // decides (from epoch 10)
    if plan.container_sysctls.is_none() {
        plan.container_sysctls = Some(
            hydo_engine::image::image_defaults(image)
                .1
                .container_sysctls,
        );
    }
    // Milestone 338: from epoch 5 a timed pause of threads finds the workload as a reaction does
    plan.pause_largest_session = hydo_engine::image::image_defaults(image)
        .1
        .pause_largest_session;
    // Milestone 556 (tentative number): from epoch 12 a run of `start_after: started` starts in
    // turn, each service a moment after the one before it
    plan.start_settle = hydo_engine::image::image_defaults(image).1.start_settle;
    // Milestone 558 (tentative number): from epoch 12 a failed run keeps the start of each
    // service's log and its error lines, not only its end
    plan.log_head = hydo_engine::image::image_defaults(image).1.log_head;
    // Milestone 409: the client partition that the image's /etc/hydo/client names
    if let Ok(t) = hydo_engine::image::embedded_file(image, "etc/hydo/client") {
        if let Some(dev) = t.trim().strip_prefix("partition ") {
            plan.layout.client_dev = dev.trim().to_string();
        }
    }
    // The musl table of the image's busybox: the words of an unmountable data disk (M131).
    let bb = plan.layout.busybox.trim_start_matches('/').to_string();
    if let Ok(bytes) = hydo_engine::image::embedded_file(image, &bb) {
        plan.layout.strerror = crate::busybox::Strerror::of_busybox(bytes.as_bytes());
    }
    // The pinned tc, ip and iptables are image facts: Plan::from_manifest leaves hydo-build's
    // placeholders where the manifest's faults need a tool; the image's manifest.sh has the paths.
    let needed = [&plan.layout.tc, &plan.layout.ip, &plan.layout.iptables]
        .iter()
        .any(|p| !p.is_empty());
    if needed {
        let sh = hydo_engine::image::embedded_file(image, "etc/hydo/manifest.sh")
            .map_err(|e| Unsupported::other(format!("{}: {e}", image.display())))?;
        let l = &mut plan.layout;
        for (field, key, what) in [
            (&mut l.tc, "HYDO_TC", "tc"),
            (&mut l.ip, "HYDO_IP", "ip"),
            (&mut l.iptables, "HYDO_IPT", "iptables"),
        ] {
            if field.is_empty() {
                continue;
            }
            match shell_var(&sh, key).filter(|v| !v.is_empty()) {
                Some(v) => *field = v,
                None => {
                    return Err(Unsupported::other(format!(
                        "{}: the manifest's faults need {what}, and the image's manifest.sh has no {key}",
                        image.display()
                    )))
                }
            }
        }
    }
    // A hydo/ folder plan's history checks (test.checks of kind linearizable / list_append) come
    // from its checks/ files, which hydo-build expanded into the manifest it compiled; the
    // embedded hydo.yaml does not carry them, so the image's manifest.sh (HYDO_CHECK_c<i>_*) is
    // the record of what the shell image's init declares and reads back (M127: on the composed
    // Redis history example the agent image printed no HYDO-CHECK line and ran no `final:`
    // read-back, so every history check was skipped).
    if let Ok(sh) = hydo_engine::image::embedded_file(image, "etc/hydo/manifest.sh") {
        plan.history = merge_history(
            std::mem::take(&mut plan.history),
            history_of_manifest_sh(&sh),
        );
    }
    Ok(plan)
}

/// An image's saved regressions as the host replays them ([`regressions_of_image`]).
#[derive(Clone, Debug)]
pub struct ImageRegressions {
    /// The plan meta the replay checks each regression against (`/etc/hydo/compose.json`, or an
    /// empty object for an image without a plan), with `regressions` set to the entries.
    pub meta: serde_json::Value,
    /// The entries, in their order.
    pub regressions: Vec<serde_json::Value>,
    /// Where they are: `None` inside the image (built before the fingerprint epoch 4), else the
    /// file beside it (`<image>.regressions.json`, Milestone 269), which may be missing.
    pub file: Option<std::path::PathBuf>,
}

/// The saved regressions of `image`, by the epoch it was built at: before epoch 4 the image's own
/// `/etc/hydo/compose.json` carries them; from epoch 4 (Milestone 269) `hydo build` writes them
/// beside the image, so editing one does not change the image's bytes.
pub fn regressions_of_image(image: &Path) -> Result<ImageRegressions, String> {
    let mut meta = hydo_engine::image::embedded_compose(image)
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let in_image = hydo_engine::image::image_defaults(image)
        .1
        .regressions_in_image;
    let (regressions, file) = if in_image {
        let r = meta
            .get("regressions")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        (r, None)
    } else {
        let r = hydo_image::read_regressions(image)?.unwrap_or_default();
        (r, Some(hydo_image::regressions_path(image)))
    };
    meta["regressions"] = serde_json::Value::Array(regressions.clone());
    Ok(ImageRegressions {
        meta,
        regressions,
        file,
    })
}

/// The history checks a run declares: those of the embedded `hydo.yaml` (`declared`) and those
/// hydo-build compiled into the image's `manifest.sh` (`built`).
///
/// - Without a check in `hydo.yaml`, the built list is the plan: a `hydo/` folder's
///   `checks/list_append_*` and `linearizable_*` files are only there (M127).
/// - A messages check takes the built declaration, whose `include:` bundles hydo build resolved
///   (docs/design/messaging.md "Bundles").
/// - A built check that `hydo.yaml` does not name is added after the declared ones. Before
///   Milestone 374 a `checks/` file beside a `checks:` section in `hydo.yaml` was dropped without
///   a word (open item 189); an image without such a pair keeps its list, so no run moves.
pub fn merge_history(
    declared: Vec<crate::schedule::history::HistCheck>,
    built: Vec<crate::schedule::history::HistCheck>,
) -> Vec<crate::schedule::history::HistCheck> {
    if declared.is_empty() {
        return built;
    }
    let mut out = declared;
    for c in out.iter_mut() {
        if c.json.contains("\"type\":\"messages\"") {
            if let Some(b) = built.iter().find(|b| b.id == c.id) {
                c.json = b.json.clone();
            }
        }
    }
    for b in built {
        if !out.iter().any(|c| c.id == b.id) {
            out.push(b);
        }
    }
    out
}

/// The history checks a manifest.sh carries (hydo-build's compile_checks: `HYDO_CHECKS` names
/// them, `HYDO_CHECK_<k>_id`, `_json` and `_final` describe each), in their order.
pub fn history_of_manifest_sh(sh: &str) -> Vec<crate::schedule::history::HistCheck> {
    let names = shell_var(sh, "HYDO_CHECKS").unwrap_or_default();
    names
        .split_whitespace()
        .filter_map(|k| {
            Some(crate::schedule::history::HistCheck {
                id: shell_var(sh, &format!("HYDO_CHECK_{k}_id"))?,
                json: shell_var(sh, &format!("HYDO_CHECK_{k}_json"))?,
                final_: shell_var(sh, &format!("HYDO_CHECK_{k}_final")).unwrap_or_default(),
            })
        })
        .collect()
}

/// The plan of an image's manifest text and its test composer plan (`/etc/hydo/compose.json`, the
/// meta hydo-build staged; M123): the manifest expanded as the explorer expands it, with that
/// meta as `_compose`, where the composer's controller reads its commands, checks and saved
/// compositions.
pub fn plan_of_embedded(text: &str, compose: Option<&str>) -> Result<Plan, Unsupported> {
    plan_of(text, compose, None)
}

/// [`plan_of_embedded`] with the image's parameter values (`/etc/hydo/params`): a manifest's
/// `params:` applied as hydo-build applied it, so `{{name}}` in a service's command or a step is
/// the built value (M128). Without `params:` in the manifest the same as [`plan_of_embedded`].
pub fn plan_of_embedded_params(
    text: &str,
    compose: Option<&str>,
    params: &[(String, String)],
) -> Result<Plan, Unsupported> {
    plan_of(text, compose, Some(params))
}

fn plan_of(
    text: &str,
    compose: Option<&str>,
    params: Option<&[(String, String)]>,
) -> Result<Plan, Unsupported> {
    let meta: Option<serde_json::Value> = match compose {
        None => None,
        Some(c) => Some(
            serde_json::from_str(c)
                .map_err(|e| Unsupported::other(format!("etc/hydo/compose.json: {e}")))?,
        ),
    };
    let m = match params {
        None => hydo_manifest::from_embedded(text, meta.as_ref()),
        Some(p) => hydo_manifest::from_embedded_params(text, meta.as_ref(), p),
    }
    .map_err(|e| Unsupported::other(e.message))?;
    match meta {
        None => Plan::from_manifest(&m),
        Some(meta) => {
            let mut d = m.data.clone();
            d["_compose"] = meta;
            Plan::from_manifest(&hydo_manifest::Manifest::from_validated(d))
        }
    }
}

/// The value of `KEY=value` (or `KEY='value'`, hydo-build's `shq`) in a manifest.sh text.
pub fn shell_var(sh: &str, key: &str) -> Option<String> {
    let v = sh
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))?;
    Some(
        match v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
            // shq writes a ' inside as '\'' (close, escaped quote, reopen)
            Some(inner) => inner.replace("'\\''", "'"),
            None => v.to_string(),
        },
    )
}

/// A run's report as the shell init's console shows it: the report lines and the notes, in order.
pub fn report_text(t: &Transcript) -> String {
    use crate::transcript::Record;
    let mut s = String::new();
    for r in &t.records {
        if let Record::Report { line, .. } | Record::Note { line, .. } = r {
            s.push_str(line);
            s.push('\n');
        }
    }
    s
}

/// A run's console as the shell init's console shows it (M128): the report lines and the notes
/// of the transcript, with the guest's own console lines (`console`: what its programs print on
/// /dev/console, with the stop that reported each) put before the report lines of the stop that
/// saw them, since the controller writes those after it has seen that stop's lines. Readers of
/// records the guest's programs print themselves (the history checkers' `HYDO-HIST` lines, the
/// SDKs' `HYDO-ASSERT` records) find them in `<tag>.log` as they do on a shell image.
pub fn console_text(t: &Transcript, console: &[(u64, String)]) -> String {
    use crate::transcript::Record;
    let mut s = String::new();
    let mut c = console.iter().peekable();
    for r in &t.records {
        if let Record::Report { n, line, .. } | Record::Note { n, line, .. } = r {
            while let Some((_, l)) = c.next_if(|(cn, _)| cn <= n) {
                s.push_str(l);
                s.push('\n');
            }
            s.push_str(line);
            s.push('\n');
        }
    }
    for (_, l) in c {
        s.push_str(l);
        s.push('\n');
    }
    s
}

/// The RESULT line of a run's conversations: `ctl=<hash>` added before `verdict=`, and the
/// controller's verdict in place of the engine's when the engine ended the run by itself
/// (Milestone 328, [`crate::runner::Finished::engine_verdict`]).
pub fn run_result(r: &RunResult, ran: &crate::drive::Ran) -> RunResult {
    let c = with_ctl(r, &ran.ctl());
    match ran.engine_verdict() {
        Some(v) => with_verdict(c, v),
        None => c,
    }
}

/// The RESULT line `r` with the verdict `v` in place of its own.
fn with_verdict(r: RunResult, v: &str) -> RunResult {
    let line = match r.line.split_once(" verdict=") {
        Some((head, _)) => format!("{head} verdict={}", v.replace('\n', " ")),
        None => return r,
    };
    RunResult::parse(&line).unwrap_or(r)
}

/// Milestone 484 (tentative number): the RESULT line of a boot that did not reach S1, with the
/// controller's verdict when the engine ended it by itself ([`Finished::engine_verdict`]): a boot
/// that used up the exit budget names the services that were not ready yet.
fn boot_result(fin: &Finished) -> Option<RunResult> {
    let r = RunResult::parse(&fin.result)?;
    Some(match &fin.engine_verdict {
        Some(v) => with_verdict(r, v),
        None => r,
    })
}

/// The RESULT line with `ctl=<hash>` added before `verdict=`.
pub fn with_ctl(r: &RunResult, ctl: &str) -> RunResult {
    let mut line = format!(
        "RESULT {} fp={} wfp={} secs={}",
        r.tag, r.fp, r.wfp, r.secs_text
    );
    for (k, v) in &r.extras {
        if k != "ctl" {
            line.push_str(&format!(" {k}={v}"));
        }
    }
    line.push_str(&format!(" ctl={ctl} verdict={}", r.verdict));
    RunResult::parse(&line).unwrap_or_else(|| r.clone())
}

/// The file names of a run's transcripts: `<prefix>control.jsonl` (the run),
/// `<prefix>control.recovery.jsonl`, `<prefix>control.boot.jsonl`.
pub fn transcript_files(prefix: &str) -> [(&'static str, String); 3] {
    [
        ("boot", format!("{prefix}control.boot.jsonl")),
        ("run", format!("{prefix}control.jsonl")),
        ("recovery", format!("{prefix}control.recovery.jsonl")),
    ]
}

/// The names a worker's run gives its files under the prefix `<tag>.` (transcripts, the services'
/// logs and commands' outputs, the resource account, the screenshots); its other files carry the
/// tag itself (`<tag>.log`, `<tag>.agent.log`, `<tag>.work.jsonl`, ...).
fn prefix_named(rest: &str) -> bool {
    rest.starts_with("control.")
        || matches!(
            rest,
            "commands"
                | "logs"
                | "resources.json"
                | "screens"
                | crate::outputs::AGENT_EVENTS
                | crate::resources::STACKS_AT_END
                | crate::resources::BUDGET_AT_END
        )
}

/// Milestone 453 (tentative number): the files of a worker's run `tag` in `from` (an
/// exploration's `consoles/`) moved into `to` under the names that the same schedule's run from
/// a fresh boot gives them (`hydo run`: the tag `one`, no prefix), and the worker's boot
/// transcript `boot` copied as `control.boot.jsonl`. So `to` holds what `hydo run --out to`
/// leaves before its `result.json`. Returns how many entries moved.
pub fn move_run_as_one(from: &Path, tag: &str, boot: Option<&Path>, to: &Path) -> usize {
    let _ = std::fs::create_dir_all(to);
    let pre = format!("{tag}.");
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(from) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix(&pre) else {
                continue;
            };
            let dst = if prefix_named(rest) {
                rest.to_string()
            } else {
                format!("one.{rest}")
            };
            let d = to.join(dst);
            let _ = std::fs::remove_dir_all(&d);
            let _ = std::fs::remove_file(&d);
            if std::fs::rename(e.path(), &d).is_ok() {
                n += 1;
            }
        }
    }
    if let Some(b) = boot {
        let (_, f) = &transcript_files("")[0];
        let _ = std::fs::copy(b, to.join(f));
    }
    n
}

/// The control summaries of the transcripts in `dir` (hydo-results `Run.control`), in the order
/// boot, run, recovery; `rel` is the directory's path relative to the result document.
pub fn controls_in(dir: &Path, prefix: &str, rel: &str) -> Vec<hydo_results::Control> {
    let mut out = Vec::new();
    for (_, f) in transcript_files(prefix) {
        if let Ok(text) = std::fs::read_to_string(dir.join(&f)) {
            if let Ok(t) = Transcript::parse(&text) {
                out.push(t.to_results(Some(&format!("{rel}{f}"))));
            }
        }
    }
    out
}

/// Write a run's files into `dir` (see the module documentation). `prefix` names the transcripts.
pub fn write_run_files(dir: &Path, tag: &str, prefix: &str, ran: &Ran, boot: Option<&Finished>) {
    for suffix in ["", ".recovery"] {
        let raw = dir.join(format!("{tag}{suffix}.log"));
        if raw.exists() {
            let _ = std::fs::rename(&raw, dir.join(format!("{tag}{suffix}.agent.log")));
        }
    }
    // `browser:` (Milestone 254): the screenshots go to `<prefix>screens/`, and their notes stay
    // in the console and the transcript file without the bytes
    let run_t = take_screens(&ran.run.transcript, &dir.join(format!("{prefix}screens")));
    // Milestone 263: the boots after reboots the guest asked for add their reports to the run's
    // (or the recovery's) report, and each has its own transcript `control.reboot<n>.jsonl`
    let more = |rec: bool| -> String {
        ran.reboots
            .iter()
            .filter(|(r, _)| *r == rec)
            .map(|(_, f)| console_text(&f.transcript, &f.console))
            .collect()
    };
    let _ = std::fs::write(
        dir.join(format!("{tag}.log")),
        console_text(&run_t, &ran.run.console) + &more(false) + &console_cut_note(dir, tag, ""),
    );
    let [b, r, rc] = transcript_files(prefix);
    let _ = std::fs::write(dir.join(&r.1), run_t.to_jsonl());
    // Milestone 420: every composed command's output, a passing one's too
    crate::outputs::write(dir, prefix, "", &ran.run.outputs);
    if let Some(rec) = &ran.recovery {
        crate::outputs::write(dir, prefix, "recovery-", &rec.outputs);
    }
    for (i, (_, f)) in ran.reboots.iter().enumerate() {
        crate::outputs::write(dir, prefix, &format!("reboot{}-", i + 1), &f.outputs);
    }
    if let Some(rec) = &ran.recovery {
        // Milestone 334: the recovery boot's files (the read-back check's pages) join the first
        // boot's, whose filmstrip the controller copied out before the power cut
        let rec_t = take_screens(&rec.transcript, &dir.join(format!("{prefix}screens")));
        let _ = std::fs::write(
            dir.join(format!("{tag}.recovery.log")),
            console_text(&rec_t, &rec.console)
                + &more(true)
                + &console_cut_note(dir, tag, ".recovery"),
        );
        let _ = std::fs::write(dir.join(&rc.1), rec_t.to_jsonl());
    }
    for (i, (_, f)) in ran.reboots.iter().enumerate() {
        let _ = std::fs::write(
            dir.join(format!("{prefix}control.reboot{}.jsonl", i + 1)),
            f.transcript.to_jsonl(),
        );
    }
    if let Some(bt) = boot {
        let _ = std::fs::write(dir.join(&b.1), bt.transcript.to_jsonl());
    }
    // Milestone 463 (tentative number): a failed run's agent events, so that its diagnosis needs
    // no replay to read them (a reboot's own stops are not kept)
    if ran.in_order().into_iter().any(crate::outputs::failed) {
        let mut convs: Vec<(&str, &Finished)> = boot.map(|bt| ("boot", bt)).into_iter().collect();
        convs.push(("run", &ran.run));
        if let Some(rec) = &ran.recovery {
            convs.push(("recovery", rec));
        }
        crate::outputs::write_agent_events(dir, prefix, &convs);
    }
}

/// Milestone 368: the prefix of the note that a console was cut. hvx keeps 64 KiB of a VM's
/// console; its engine leaves `<tag><suffix>.console-cut` beside the console when the guest
/// filled it, and the run's console ends with this note, so that the run's warnings and the
/// history checks can say that later records are missing. No hash covers it.
pub const CONSOLE_CUT_NOTE: &str = "HYDO-CONSOLE-CUT";

/// The `HYDO-CONSOLE-CUT <words>` line (with its newline) for the console `<tag><suffix>` of
/// `dir`, or "" when the engine left no note file. The file is taken (removed), so that a later
/// run of the same tag does not find it.
pub fn console_cut_note(dir: &Path, tag: &str, suffix: &str) -> String {
    let p = dir.join(format!("{tag}{suffix}.console-cut"));
    match std::fs::read_to_string(&p) {
        Ok(w) => {
            let _ = std::fs::remove_file(&p);
            format!("{CONSOLE_CUT_NOTE} {}\n", w.trim())
        }
        Err(_) => String::new(),
    }
}

/// The screenshot notes of a transcript (`HYDO-SCREEN`, schedule/screens.rs) written as files
/// into `out`, with `index.jsonl` (one line per file, without its bytes; appended to, so that a
/// recovery boot's files join the first boot's); the transcript comes back with each such note
/// cut to its short line. A transcript without such notes comes back as it is, and `out` is not
/// made.
pub fn take_screens(t: &Transcript, out: &Path) -> Transcript {
    use crate::transcript::Record;
    let mut t = t.clone();
    let mut index = String::new();
    for r in t.records.iter_mut() {
        if let Record::Note { line, .. } = r {
            if let Some((file, bytes, short)) = crate::schedule::screens::of_note(line) {
                let _ = std::fs::create_dir_all(out);
                if file == crate::schedule::screens::FILM {
                    // a recovery boot's filmstrip (the read-back check's pages) follows the
                    // first boot's, which the controller copied at the power cut
                    let mut all = std::fs::read(out.join(&file)).unwrap_or_default();
                    all.extend_from_slice(&bytes);
                    let _ = std::fs::write(out.join(&file), all);
                } else {
                    let _ = std::fs::write(out.join(&file), bytes);
                }
                index.push_str(&short.to_string());
                index.push('\n');
                *line = format!("{} {short}", crate::schedule::screens::NOTE);
            }
        }
    }
    if !index.is_empty() {
        let path = out.join("index.jsonl");
        let mut all = std::fs::read_to_string(&path).unwrap_or_default();
        for l in index.lines() {
            if !all.lines().any(|x| x == l) {
                all.push_str(l);
                all.push('\n');
            }
        }
        let _ = std::fs::write(&path, all);
    }
    t
}

/// A RESULT for a run that did not happen (no VM ran).
fn refused(tag: &str, verdict: &str) -> RunResult {
    RunResult::parse(&format!(
        "RESULT {tag} fp=0 wfp=0 secs=0 verdict={}",
        verdict.replace('\n', " ")
    ))
    .expect("a RESULT line")
}

/// The verdict of a schedule the controller cannot drive.
pub fn unsupported_verdict(why: &str) -> String {
    format!("UNSUPPORTED on an agent image: {why}")
}

/// The driver of one run conversation over a worker's lock-step session.
struct RunDriver<'b> {
    booted: &'b Booted,
    schedule: &'b Schedule,
    policy: &'b Policy,
    from: RunFrom,
    ran: Option<Ran>,
    /// Milestone 406: the resource account, given to the run's link and taken back after it.
    account: Option<crate::resources::Taker>,
    /// Milestone 467: [`AgentEngine::quiet`].
    quiet: bool,
}

/// End an engine run that the host cannot carry on (the engine waits at a stop) with an ERROR.
fn end_broken(ls: &mut Lockstep<'_>, e: &DriveError) -> Result<RunResult, EngineError> {
    if ls.finished() {
        return Err(EngineError::Protocol(format!("control: {e}")));
    }
    let v = format!("HYDO-ORACLE: ERROR control: {e}").replace('\n', " ");
    ls.end(Some(&v))
}

impl Driver for RunDriver<'_> {
    fn drive(&mut self, ls: &mut Lockstep<'_>) -> Result<RunResult, EngineError> {
        let r = {
            let mut link = LockstepLink::new(ls)
                .with_account(self.account.take())
                .with_quiet(self.quiet);
            let r = drive::run(
                &mut link,
                self.booted,
                self.schedule,
                self.from,
                self.policy,
            )
            .map(|ran| (ran, link.result.take()));
            self.account = link.account.take();
            r
        };
        match r {
            Ok((ran, result)) => {
                let result = result
                    .or_else(|| RunResult::parse(ran.result_line()))
                    .ok_or_else(|| EngineError::Protocol(ran.result_line().to_string()))?;
                self.ran = Some(ran);
                Ok(result)
            }
            Err(DriveError::Run(RunError::Link(e))) => Err(EngineError::Protocol(e.0)),
            Err(e) => end_broken(ls, &e),
        }
    }
}

/// An engine for one agent image (see the module documentation).
#[derive(Clone)]
pub struct AgentEngine {
    pub inner: Arc<dyn ControlledEngine + Send + Sync>,
    pub plan: Plan,
    pub cadence: u64,
    /// A SPIN on hvm or kvm runs again in the rewind mode (`hydo_config::run::Control::spin_rewind`,
    /// default on; `HVM_SPIN_REWIND=0` turns it off).
    pub spin_rewind: bool,
    /// Milestone 406: the resource account of each run (`hydo_config::run::Control::resources`,
    /// default on; `HYDO_RESOURCES=0` turns it off). It is taken only when the guest kernel's
    /// `System.map` is beside the kernel.
    pub resources: bool,
    /// Milestone 568 (tentative number): the leak finder's readings, one after every this many
    /// of the workload's commands (`hydo_config::run::Control::leaks`, `HYDO_LEAKS`, `--leaks`);
    /// None: off. It needs the resource account.
    pub leaks: Option<u64>,
    /// Milestone 467: `QUIET` where the controller allows it
    /// (`hydo_config::run::Control::quiet_stops`, default on; `HYDO_QUIET_STOPS=0` turns it
    /// off). The run is the same either way.
    pub quiet: bool,
    /// Milestone 514 (tentative number): `HYDO_LOOP_CLOCK` (None: the image's epoch decides,
    /// [`AgentEngine::loop_on`]).
    pub loop_clock: Option<bool>,
    /// Milestone 514 (tentative number): the loops that the boots of this engine's workers
    /// needed, in the order found; the next worker boots with them in `loop=` at once.
    /// Milestone 524 (tentative number): also the loops that the workers' runs found after S1,
    /// in the order of their addresses. A worker whose boot lacks some of them boots again
    /// before its next schedule ([`AgentWorker::catch_up`]), so later schedules need no search.
    pub boot_loops: Arc<std::sync::Mutex<Vec<u64>>>,
}

impl AgentEngine {
    pub fn new(inner: Arc<dyn ControlledEngine + Send + Sync>, plan: Plan) -> AgentEngine {
        let cadence = default_cadence(inner.kind());
        AgentEngine {
            inner,
            plan,
            cadence,
            spin_rewind: true,
            resources: true,
            leaks: None,
            quiet: true,
            loop_clock: None,
            boot_loops: Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    /// Milestone 514 (tentative number): whether a SPIN at a loop runs again with `loop=`:
    /// `HYDO_LOOP_CLOCK`, else the image's fingerprint epoch.
    pub fn loop_on(&self, spec: &BootSpec) -> bool {
        self.loop_clock
            .unwrap_or_else(|| hydo_image::defaults(spec.epoch, "x86_64").loop_clock)
    }

    /// One boot of a worker ([`Engine::start`]), with the loop clock at `loops` (Milestone 514,
    /// tentative number; none: without `loop=`).
    fn start_once(
        &self,
        spec: &BootSpec,
        stderr_log: &Path,
        loops: &[u64],
    ) -> Result<AgentWorker, EngineError> {
        let boot_s = with_loops(
            &Schedule {
                host: vec![HostToken::Rb(self.cadence)],
                guest: Vec::new(),
            },
            loops,
        );
        let mut cb = self.inner.start_controlled(spec, &boot_s, stderr_log)?;
        // Milestone 449: a boot that the engine ends keeps the services' logs at its end
        // (`<worker>.logs/`), read from the stop's state; the account itself is not written
        let worker = stderr_log
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "worker".into());
        let stacks_file = spec
            .outdir
            .join(crate::resources::stacks_file_name(&format!("{worker}.")));
        let _ = std::fs::remove_file(&stacks_file);
        let taker = self.account_setup(spec).map(|s| {
            crate::resources::Taker::new(s, spec.outdir.join(format!("{worker}.resources.dump")))
                .logs_only()
                .with_stacks(stacks_file)
                .with_engine_log(stderr_log.to_path_buf())
        });
        let booted = {
            let mut ls = cb.session(None);
            let mut link = LockstepLink::new(&mut ls)
                .with_account(taker)
                .with_quiet(self.quiet);
            drive::boot(&mut link, &self.plan, &boot_s, RunOpts::default())
        };
        let boot_file = stderr_log.with_extension("control.boot.jsonl");
        // Milestone 536 (tentative number): a boot whose loop search found loops reached S1 with
        // the loop clock counting there from a point that the host's timing chose; its S1 is no
        // fresh boot's. Its engine's RESULT names the loops, and the boot counts as failed, so
        // that the worker boots again with them in `loop=` ([`AgentEngine::start_agent`]).
        let booted = match booted {
            Ok(b)
                if self.loop_on(spec) && !hydo_engine::spin_loops_at(&b.boot.result).is_empty() =>
            {
                let _ = std::fs::write(&boot_file, b.boot.transcript.to_jsonl());
                let _ = std::fs::write(
                    stderr_log.with_extension(BOOT_RESULT),
                    format!("{}\n", b.boot.result.trim_end()),
                );
                if let Ok(w) = cb.ready() {
                    let _ = w.close();
                }
                return Err(EngineError::NotReady(format!(
                    "the agent image's boot found loops without exits: {}",
                    b.boot.result.trim_end()
                )));
            }
            other => other,
        };
        match booted {
            Ok(b) => {
                let _ = std::fs::write(&boot_file, b.boot.transcript.to_jsonl());
                let w = cb.ready()?;
                Ok(AgentWorker {
                    inner: Some(w),
                    kind: self.inner.kind(),
                    resources: self.account_setup(spec),
                    leaks: self.leaks,
                    booted: b,
                    cadence: self.cadence,
                    outdir: spec.outdir.clone(),
                    spin_rewind: self.spin_rewind,
                    quiet: self.quiet,
                    recs: std::collections::HashMap::new(),
                    prefix: crate::prefix::Store::new(crate::prefix::keep(self.inner.kind())),
                    errlog: stderr_log.to_path_buf(),
                    // Milestone 524 (tentative number): on both engines with a loop clock, also
                    // without the search, because a schedule's own `loop=` needs it
                    fresh: matches!(self.inner.kind(), EngineKind::Hvm | EngineKind::Kvm).then(
                        || FreshRun {
                            engine: self.clone(),
                            spec: spec.clone(),
                            loops: loops.to_vec(),
                            search: self.loop_on(spec),
                        },
                    ),
                    ran_as: None,
                })
            }
            Err(e) => {
                if let DriveError::Boot(_, fin) = &e {
                    let _ = std::fs::write(&boot_file, fin.transcript.to_jsonl());
                    crate::outputs::write(&spec.outdir, &format!("{worker}."), "", &fin.outputs);
                    crate::outputs::write_agent_events(
                        &spec.outdir,
                        &format!("{worker}."),
                        &[("boot", fin)],
                    );
                    // Milestone 456 (tentative number): the boot's RESULT line, so that `hydo
                    // explore --first-run` gives the failed boot's run folder without a boot of
                    // `hydo run` ([`BOOT_RESULT`])
                    let line = boot_result(fin)
                        .map(|r| r.line)
                        .unwrap_or_else(|| fin.result.clone());
                    let _ = std::fs::write(
                        stderr_log.with_extension(BOOT_RESULT),
                        format!("{}\n", line.trim_end()),
                    );
                }
                if let Ok(w) = cb.ready() {
                    let _ = w.close();
                }
                Err(EngineError::NotReady(format!(
                    "the agent image's boot: {e}"
                )))
            }
        }
    }

    /// With the host controller's configuration (M144).
    pub fn with_control(mut self, c: &hydo_config::run::Control) -> AgentEngine {
        self.spin_rewind = c.spin_rewind;
        self.plan.cost = c.cost;
        self.resources = c.resources;
        self.leaks = c.leaks;
        self.quiet = c.quiet_stops;
        self.loop_clock = c.loop_clock;
        self
    }

    /// Milestone 432 (tentative number): the `eventually` checks whose violation is one of the
    /// finding keys `keys` (`hydo explore --known-findings`) stop waiting at a failing try
    /// [`crate::plan::KNOWN_WAIT_S`] seconds after their anchor, instead of at their deadline:
    /// the exploration counts such a run as the known finding and neither runs it again nor
    /// shrinks it. The names of the checks it changed.
    pub fn with_known(mut self, keys: &[String]) -> (AgentEngine, Vec<String>) {
        let mut ids = Vec::new();
        for inv in self.plan.invariants.iter_mut() {
            if let Some(lv) = inv.live.as_mut() {
                if keys.contains(&crate::plan::invariant_key(&inv.id)) {
                    lv.known = true;
                    ids.push(inv.id.clone());
                }
            }
        }
        (self, ids)
    }

    /// What the resource account of a run on `spec` needs (Milestone 406); None when it is off
    /// or the guest kernel has no `System.map` beside it.
    fn account_setup(&self, spec: &BootSpec) -> Option<Arc<crate::resources::Setup>> {
        if !self.resources {
            return None;
        }
        crate::resources::Setup::of(&self.plan, &spec.kernel)
            .ok()
            .map(|s| Arc::new(s.with_image(&spec.image)))
    }

    /// Milestone 511 (tentative number): why this engine's runs take no resource account
    /// although it is on (`HYDO_RESOURCES`, on by default): the guest kernel `kernel` has no
    /// `System.map` beside it. A line for people, said once per command, so that a run without
    /// the account is not taken for one with it (its accounts are missing, and on the Mac its
    /// runs are quicker). None when the account is off or is taken.
    pub fn account_off(&self, kernel: &Path) -> Option<String> {
        if !self.resources {
            return None;
        }
        crate::resources::Setup::of(&self.plan, kernel)
            .err()
            .map(|why| crate::resources::off_line(&why))
    }

    /// The engine for `image`, its plan read from the image. A shell-init image (built before
    /// Milestone 136) is refused ([`hydo_engine::image::control`]), and so is an agent image whose
    /// protocol or plan this hydo cannot drive.
    pub fn for_image(
        inner: Arc<dyn ControlledEngine + Send + Sync>,
        image: &Path,
    ) -> Result<AgentEngine, String> {
        let proto = hydo_engine::image::control(image).map_err(|e| e.to_string())?;
        if !hydo_agent_proto::HOST_PROTOCOLS.contains(&proto) {
            return Err(format!(
                "{}: the image's agent speaks agent protocol {proto}; this hydo knows {:?}",
                image.display(),
                hydo_agent_proto::HOST_PROTOCOLS
            ));
        }
        let mut plan = plan_of_image(image).map_err(|e| {
            format!(
                "{}: this agent image cannot be run yet: {e}",
                image.display()
            )
        })?;
        // Milestone 328: what a root that does not fit into guest RAM is reported with
        let ram = image_guest(image).map(|g| g.ram_mib).unwrap_or(1024);
        plan.root_fit = crate::plan::RootFit::of_image(image, ram as u64);
        if inner.kind() == EngineKind::Kvm && plan.services.iter().any(|s| s.own_clock) {
            let rec = hydo_engine::image::image_record(image)?;
            let variant = rec.as_ref().and_then(|r| r.kernel_variant.as_deref());
            if let Some(why) = kvm_own_clock_refusal(&plan, variant) {
                return Err(format!("{}: {why}", image.display()));
            }
        }
        Ok(AgentEngine::new(inner, plan))
    }

    /// Whether the controller drives `schedule` on this image (the cadence and the seams); the
    /// refusal is a message for people.
    pub fn check(&self, schedule: &Schedule) -> Result<(Schedule, Schedule), String> {
        let (full, eng) = engine_schedule(schedule, self.cadence)?;
        drive::check(&self.plan, &full).map_err(|u| u.to_string())?;
        Ok((full, eng))
    }

    /// A fresh-boot run under `policy` (`hydo run`; `hydo repro --transcript`: a replay).
    /// Files go to `spec.outdir` with tag `one`, the transcripts as `control*.jsonl`.
    pub fn one_with(
        &self,
        spec: &BootSpec,
        schedule: &Schedule,
        policy: &Policy,
    ) -> Result<OneRun, EngineError> {
        self.one_final(spec, schedule, policy).map(|(r, _)| r)
    }

    /// [`AgentEngine::one_with`], and the schedule of the run it reports: the one given, or the
    /// one it ran again (Milestone 524, tentative number).
    pub fn one_final(
        &self,
        spec: &BootSpec,
        schedule: &Schedule,
        policy: &Policy,
    ) -> Result<(OneRun, Schedule), EngineError> {
        let mut cur = schedule.clone();
        let mut r = self.one_once(spec, &cur, policy)?;
        let loops = self.loop_on(spec);
        loop {
            let res = match (policy, &r.result) {
                (Policy::Schedule, Some(res)) => res,
                _ => return Ok((r, cur)),
            };
            let kind = self.inner.kind();
            let (s, why) = if let Some(s) = rewind_again(kind, res, &cur, self.spin_rewind) {
                (s, "in the engine's rewind mode")
            } else if let Some(s) = loop_again(kind, res, &cur, loops) {
                // Milestone 514 (tentative number): with the loop clock at the loop it named
                (s, "with the loop clock at the loop the engine named")
            } else {
                return Ok((r, cur));
            };
            let mut r2 = self.one_once(spec, &s, policy)?;
            r2.output = format!(
                "{}hydo: the run ended as SPIN; ran it again {why} ({s})\n{}",
                r.output, r2.output
            );
            r2.wall += r.wall;
            r = r2;
            cur = s;
        }
    }

    fn one_once(
        &self,
        spec: &BootSpec,
        schedule: &Schedule,
        policy: &Policy,
    ) -> Result<OneRun, EngineError> {
        let t0 = Instant::now();
        let (full, eng) = self.check(schedule).map_err(EngineError::Unsupported)?;
        let _ = std::fs::create_dir_all(&spec.outdir);
        let errlog = spec.outdir.join("one.engine.err");
        let _ = std::fs::remove_file(&errlog);
        let acc_file = spec.outdir.join(crate::resources::file_name(""));
        let _ = std::fs::remove_file(&acc_file);
        // Milestone 466: every thread's stack where the engine ends the run
        let stacks_file = spec.outdir.join(crate::resources::stacks_file_name(""));
        let _ = std::fs::remove_file(&stacks_file);
        let _ = std::fs::remove_file(spec.outdir.join(crate::resources::BUDGET_AT_END));
        let taker = self.account_setup(spec).map(|s| {
            crate::resources::Taker::new(s, spec.outdir.join("resources.dump"))
                .in_engine(crate::resources::reads_in_engine(self.inner.kind()))
                .with_stacks(stacks_file.clone())
                .with_engine_log(errlog.clone())
                .with_leaks(self.leaks)
        });
        let mut cr = self.inner.one_controlled(spec, &eng, &errlog)?;
        let mut note = String::new();
        let taken;
        let got = {
            let mut ls = cr.session(None);
            let r = {
                let mut link = LockstepLink::new(&mut ls)
                    .with_account(taker)
                    .with_quiet(self.quiet);
                let r = drive::one(&mut link, &self.plan, &full, policy)
                    .map(|x| (x, link.result.take()));
                taken = link.account.take();
                r
            };
            match r {
                Ok(((b, ran), result)) => {
                    let result = result.or_else(|| RunResult::parse(ran.result_line()));
                    Ok((Some(b), Some(ran), result))
                }
                Err(DriveError::Boot(v, fin)) => {
                    note = format!("hydo: the agent image's boot did not reach S1: {v}\n");
                    let result = boot_result(&fin);
                    let _ = std::fs::write(
                        spec.outdir.join("control.boot.jsonl"),
                        fin.transcript.to_jsonl(),
                    );
                    // Milestone 449: what the boot read of the services' logs and commands, and
                    // the logs at the engine's end when the engine ended the boot
                    crate::outputs::write(&spec.outdir, "", "", &fin.outputs);
                    // Milestone 463 (tentative number): and the agent's events
                    crate::outputs::write_agent_events(&spec.outdir, "", &[("boot", &fin)]);
                    Ok((None, None, result))
                }
                Err(DriveError::Run(RunError::Link(e))) => Err(e.0),
                Err(e) => end_broken(&mut ls, &e)
                    .map(|r| (None, None, Some(r)))
                    .map_err(|x| x.to_string()),
            }
        };
        let code = cr.wait()?;
        if let Some(t) = taken {
            crate::resources::write(&spec.outdir, "", &t.finish());
        }
        let mut output = std::fs::read_to_string(&errlog).unwrap_or_default();
        output.push_str(&note);
        let result = match got {
            Ok((b, Some(ran), result)) => {
                write_run_files(&spec.outdir, "one", "", &ran, b.as_ref().map(|b| &b.boot));
                result.map(|r| run_result(&r, &ran))
            }
            Ok((_, None, result)) => result,
            Err(e) => {
                output.push_str(&format!("hydo: the controlled run broke: {e}\n"));
                None
            }
        };
        if let Some(r) = &result {
            output.push_str(&r.line);
            output.push('\n');
        }
        Ok(OneRun {
            result,
            output,
            exit_code: code,
            wall: t0.elapsed(),
        })
    }
}

impl Engine for AgentEngine {
    fn kind(&self) -> EngineKind {
        self.inner.kind()
    }

    fn one(&self, spec: &BootSpec, schedule: &Schedule) -> Result<OneRun, EngineError> {
        self.one_with(spec, schedule, &Policy::Schedule)
    }

    fn start(&self, spec: &BootSpec, stderr_log: &Path) -> Result<Box<dyn Worker>, EngineError> {
        Ok(Box::new(self.start_agent(spec, stderr_log)?))
    }

    fn repro_line(&self, spec: &BootSpec, schedule: &Schedule) -> String {
        format!("hydo run --image {} \"{schedule}\"", spec.image.display())
    }

    fn fingerprint_scheme(&self) -> &'static str {
        self.inner.fingerprint_scheme()
    }

    fn worker_memory(&self, spec: &BootSpec) -> hydo_engine::WorkerMemory {
        self.inner.worker_memory(spec)
    }

    fn max_workers(&self, spec: &BootSpec) -> usize {
        self.inner.max_workers(spec)
    }
}

impl AgentEngine {
    /// [`Engine::start`]: a worker booted with the loop clock at the pool's loops
    /// ([`AgentEngine::boot_loops`]).
    fn start_agent(&self, spec: &BootSpec, stderr_log: &Path) -> Result<AgentWorker, EngineError> {
        // Milestone 514 (tentative number): a boot that ends as a SPIN at a loop of user code
        // boots again with the loop clock there; the next workers boot with it at once
        let mut tries = 0;
        loop {
            let used = self
                .boot_loops
                .lock()
                .map(|l| l.clone())
                .unwrap_or_default();
            let _ = std::fs::remove_file(stderr_log.with_extension(BOOT_RESULT));
            let e = match self.start_once(spec, stderr_log, &used) {
                Ok(w) => return Ok(w),
                Err(e) => e,
            };
            let line =
                std::fs::read_to_string(stderr_log.with_extension(BOOT_RESULT)).unwrap_or_default();
            // Milestone 517 (tentative number): every loop that the boot's search found
            let found = hydo_engine::spin_loops_at(&line);
            if found.is_empty()
                || !self.loop_on(spec)
                || !matches!(self.inner.kind(), EngineKind::Hvm | EngineKind::Kvm)
                || tries >= hydo_schedule::LOOP_MAX
            {
                return Err(e);
            }
            let all = match self.boot_loops.lock() {
                Ok(mut l) => {
                    // another worker's boot may have added some meanwhile
                    let Some(all) = loops_with(&l, &found)
                        .or_else(|| (l.as_slice() != used.as_slice()).then(|| l.clone()))
                    else {
                        return Err(e);
                    };
                    *l = all.clone();
                    all
                }
                Err(_) => return Err(e),
            };
            if !self.quiet || tries == 0 {
                let at: Vec<String> = found.iter().map(|a| format!("{a:#x}")).collect();
                eprintln!(
                    "hydo: the boot ended as SPIN at loops of user code at {}; booting again with the loop clock there (loop={})",
                    at.join(" "),
                    all.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(",")
                );
            }
            tries += 1;
        }
    }
}

/// The extension of the file beside a worker's `stderr_log` (`worker-<n>.boot.result`) that
/// holds the engine's RESULT line of a boot that did not reach S1 (Milestone 456, tentative
/// number).
pub const BOOT_RESULT: &str = "boot.result";

/// A booted agent image (see the module documentation).
pub struct AgentWorker {
    /// None only between the end of a worker's engine and its new boot
    /// ([`AgentWorker::reboot`], Milestone 524, tentative number).
    inner: Option<Box<dyn ControlledWorker>>,
    kind: EngineKind,
    /// Milestone 406: what each run's resource account needs (None: not taken).
    resources: Option<Arc<crate::resources::Setup>>,
    /// Milestone 568 (tentative number): [`AgentEngine::leaks`].
    leaks: Option<u64>,
    booted: Booted,
    cadence: u64,
    outdir: PathBuf,
    spin_rewind: bool,
    /// Milestone 467: [`AgentEngine::quiet`].
    quiet: bool,
    /// The state search's recordings: each snapshot's parent stops up to the snapshot
    /// (docs/design/state-search.md), and what the parent's resource account read up to it
    /// (Milestone 563, tentative number).
    recs: std::collections::HashMap<
        String,
        (
            Arc<Vec<crate::search::RecStop>>,
            Option<crate::resources::Progress>,
        ),
    >,
    /// The snapshots of shrinks' runs (Milestone 340, [`crate::prefix`]).
    prefix: crate::prefix::Store,
    /// Milestone 484 (tentative number): the worker engine's diagnostics, where it writes the
    /// summary of a phase that used up its exit budget ([`crate::resources::Taker::with_engine_log`]).
    errlog: PathBuf,
    /// Milestone 517 (tentative number): the run from a fresh boot of a schedule whose run from
    /// S1 ended as a SPIN at a loop that this worker's boot did not count at (None: the engine
    /// has no loop clock).
    fresh: Option<FreshRun>,
    /// Milestone 524 (tentative number): the schedule that the last run ran, when it is not the
    /// one given ([`Worker::ran_as`]).
    ran_as: Option<Schedule>,
}

/// Milestone 517 (tentative number): what a worker needs to run a schedule from a fresh boot
/// with the loop clock, as `hydo run` of the schedule does ([`AgentEngine::one_with`]). The
/// loop clock counts from the start of a conversation, so a loop that a worker's run finds
/// after S1 cannot join that worker's conversation.
#[derive(Clone)]
struct FreshRun {
    engine: AgentEngine,
    spec: BootSpec,
    /// the loops of this worker's boot (`loop=` of its boot schedule)
    loops: Vec<u64>,
    /// whether a SPIN at a loop runs again with the loop clock there ([`AgentEngine::loop_on`])
    search: bool,
}

/// The engine of a worker (Err: it ended in a failed [`AgentWorker::reboot`], Milestone 524,
/// tentative number).
fn live(
    inner: &mut Option<Box<dyn ControlledWorker>>,
) -> Result<&mut Box<dyn ControlledWorker>, EngineError> {
    inner
        .as_mut()
        .ok_or_else(|| EngineError::NotReady("the worker's new boot failed".into()))
}

/// The driver of a state search's run: a recording run from S1, or a branch from a snapshot.
struct SearchDriver<'b> {
    booted: &'b Booted,
    schedule: &'b Schedule,
    policy: crate::search::SnapPolicy,
    parent: Option<&'b [crate::search::RecStop]>,
    ran: Option<Ran>,
    stops: Vec<crate::search::RecStop>,
    features: Vec<String>,
    taken: Vec<crate::search::Taken>,
    snap_secs: f64,
    /// Milestone 563 (tentative number): the run's resource account, as a [`RunDriver`]'s. A
    /// branch's starts from what its parent's had read at the snapshot.
    account: Option<crate::resources::Taker>,
}

impl Driver for SearchDriver<'_> {
    fn drive(&mut self, ls: &mut Lockstep<'_>) -> Result<RunResult, EngineError> {
        use crate::search::{BranchLink, RecLink};
        let r = {
            let mut link = LockstepLink::new(ls).with_account(self.account.take());
            let r = {
                let mut br;
                let inner: &mut dyn crate::runner::Link = match self.parent {
                    Some(p) => {
                        br = BranchLink::new(p, Some(&mut link));
                        &mut br
                    }
                    None => &mut link,
                };
                let mut rec = RecLink::new(inner, self.policy.clone());
                let r = drive::run(
                    &mut rec,
                    self.booted,
                    self.schedule,
                    RunFrom::Restored,
                    &Policy::Schedule,
                );
                self.stops = std::mem::take(&mut rec.stops);
                self.features = std::mem::take(&mut rec.features);
                self.taken = std::mem::take(&mut rec.taken);
                self.snap_secs = rec.snap_secs;
                r
            };
            self.account = link.account.take();
            r.map(|ran| (ran, link.result.take()))
        };
        match r {
            Ok((ran, result)) => {
                let result = result
                    .or_else(|| RunResult::parse(ran.result_line()))
                    .ok_or_else(|| EngineError::Protocol(ran.result_line().to_string()))?;
                self.ran = Some(ran);
                Ok(result)
            }
            Err(DriveError::Run(RunError::Link(e))) => Err(EngineError::Protocol(e.0)),
            Err(e) => end_broken(ls, &e),
        }
    }
}

/// Milestone 563 (tentative number): the resource account of a run that continues from a
/// snapshot whose run's account had read `from` up to it: `taker` goes on from there, so the
/// run's account is its run from S1's. A run from S1 (`from` None) keeps `taker` as it is.
fn branch_account(
    taker: Option<crate::resources::Taker>,
    from: Option<&Option<crate::resources::Progress>>,
) -> Option<crate::resources::Taker> {
    match (taker, from) {
        (Some(t), Some(Some(p))) => Some(t.resume(p)),
        (t, _) => t,
    }
}

/// Whether a branch's schedule sends its parent's commands up to the parent's snapshot: its
/// controller over the parent's recorded stops, without a VM (docs/design/state-search.md).
pub fn check_branch(
    booted: &Booted,
    schedule: &Schedule,
    parent: &[crate::search::RecStop],
) -> Result<(), String> {
    let mut br = crate::search::BranchLink::new(parent, None);
    match drive::run(
        &mut br,
        booted,
        schedule,
        RunFrom::Restored,
        &Policy::Schedule,
    ) {
        Err(DriveError::Run(RunError::Link(e))) if e.0 == crate::search::REACHED => Ok(()),
        Err(e) => Err(e.to_string()),
        Ok(_) => Err("state search: the branch's run ended before its snapshot".into()),
    }
}

impl AgentWorker {
    /// [`Worker::run`] under `policy` (a replay of recorded transcripts, or the schedule's).
    ///
    /// Milestone 524 (tentative number): with the loop clock, the schedule's run is the run of
    /// the schedule with this worker's boot loops in `loop=` ([`Worker::ran_as`]):
    ///
    /// - A schedule without `loop=` runs from S1 on a boot with the pool's loops
    ///   ([`AgentWorker::catch_up`]). A SPIN at a loop that the boot lacks adds the loop to the
    ///   pool's, the worker boots again with them, and the schedule runs again from S1. The
    ///   reported schedule has the boot's loops in `loop=`, so `hydo run` of it counts at the
    ///   same addresses on any host.
    /// - A schedule whose `loop=` is the boot's runs from S1. A SPIN at a new loop runs it from
    ///   a fresh boot with the new loop added, as `hydo run` of it does.
    /// - A schedule with another `loop=` runs from a fresh boot, as `hydo run` of it does.
    pub fn run_with(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        policy: &Policy,
    ) -> Result<RunResult, EngineError> {
        self.ran_as = None;
        if !matches!(policy, Policy::Schedule) || self.fresh.is_none() {
            return self.run_plain(tag, schedule, policy);
        }
        let own = loops_of(schedule);
        if !own.is_empty() && !self.boots_with(&own) {
            return Ok(match self.fresh_run(tag, schedule) {
                Some(r) => r,
                None => self.run_plain(tag, schedule, policy)?,
            });
        }
        if own.is_empty() {
            self.catch_up(tag)?;
        }
        let mut tries = 0;
        loop {
            let r = self.run_plain(tag, schedule, policy)?;
            let found = self.new_loops(&r);
            if found.is_empty() {
                self.ran_as = self.with_boot_loops(schedule);
                return Ok(r);
            }
            self.remember(&found);
            if !own.is_empty() {
                // the schedule's own loops and the new ones, from a fresh boot
                let mut all = own.clone();
                for a in &found {
                    if !all.contains(a) && all.len() < hydo_schedule::LOOP_MAX {
                        all.push(*a);
                    }
                }
                all.sort_unstable();
                let again = with_loops(schedule, &all);
                return Ok(self.fresh_run(tag, &again).unwrap_or(r));
            }
            tries += 1;
            if tries > hydo_schedule::LOOP_MAX || !self.pool_has(&found) {
                // no room for the new loops: the SPIN stands, as at a full `loop=`
                self.ran_as = self.with_boot_loops(schedule);
                return Ok(r);
            }
            let at: Vec<String> = found.iter().map(|a| format!("{a:#x}")).collect();
            eprintln!(
                "hydo: {tag}: the run ended as SPIN at loops of user code at {} that the worker's \
                 boot did not count at; the worker boots again with the loop clock there and runs \
                 the schedule again from S1 (Milestone 524)",
                at.join(" ")
            );
            self.reboot()?;
        }
    }

    /// One run from S1 under `policy`, and again in the engine's rewind mode after a SPIN at a
    /// counter loop.
    fn run_plain(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        policy: &Policy,
    ) -> Result<RunResult, EngineError> {
        let r = self.run_once(tag, schedule, policy)?;
        Ok(
            match (
                policy,
                rewind_again(self.kind, &r, schedule, self.spin_rewind),
            ) {
                (Policy::Schedule, Some(again)) => {
                    say_rewind_again(tag);
                    self.run_once(tag, &again, policy)?
                }
                _ => r,
            },
        )
    }

    /// Milestone 524 (tentative number): before a run of the state search or of a shrink: true
    /// when the schedule's own `loop=` is not the boot's, so that it runs from a fresh boot
    /// ([`AgentWorker::run_with`]); else the worker catches up with the pool's loops first
    /// (`fresh_ok`: a run that may start from a new boot, not a branch from this boot's
    /// snapshot).
    fn loops_first(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        fresh_ok: bool,
    ) -> Result<bool, EngineError> {
        if self.fresh.is_none() {
            return Ok(false);
        }
        let own = loops_of(schedule);
        if !own.is_empty() {
            return Ok(!self.boots_with(&own));
        }
        if fresh_ok {
            self.catch_up(tag)?;
        }
        Ok(false)
    }

    /// The loops of this worker's boot (`loop=` of its boot schedule; Milestone 524, tentative
    /// number).
    fn boot_loops(&self) -> Vec<u64> {
        self.fresh
            .as_ref()
            .map(|f| f.loops.clone())
            .unwrap_or_default()
    }

    /// Whether this worker's boot counts at the loops `l` and at no others: the engines keep the
    /// addresses as a set (Milestone 524, tentative number).
    fn boots_with(&self, l: &[u64]) -> bool {
        let mut a = l.to_vec();
        a.sort_unstable();
        a.dedup();
        let mut b = self.boot_loops();
        b.sort_unstable();
        b.dedup();
        a == b
    }

    /// `s` with this worker's boot loops in `loop=`, when it has none and the boot has some:
    /// the schedule that a run of `s` from S1 ran (Milestone 524, tentative number).
    fn with_boot_loops(&self, s: &Schedule) -> Option<Schedule> {
        let b = self.boot_loops();
        (!b.is_empty() && loops_of(s).is_empty()).then(|| with_loops(s, &b))
    }

    /// Milestone 536 (tentative number): a run again of a reported schedule without `loop=`
    /// ([`Worker::run_exact`]) on a boot that counts at loops: its run from a fresh boot without
    /// them, as `hydo run` of it does. The first run ran without the loop clock, on a boot from
    /// before the pool found its loops; a run from this boot's S1 would count at them and give
    /// another value. None: the schedule names its loops, or the boot counts at none.
    fn exact_fresh(&mut self, tag: &str, s: &Schedule) -> Option<RunResult> {
        if self.fresh.is_none() || !loops_of(s).is_empty() || self.boot_loops().is_empty() {
            return None;
        }
        self.fresh_run(tag, s)
    }

    /// Milestone 536 (tentative number): the schedule that a run of `s` from S1 runs and records:
    /// `s` with this worker's boot loops in `loop=` ([`AgentWorker::with_boot_loops`]), else `s`.
    /// The run's control transcript names the schedule it ran, so its `ctl` is the value that a
    /// run again of the reported schedule ([`Worker::ran_as`]) and `hydo run` of it give.
    /// Before, the transcript named the given schedule without `loop=`, and the explorer judged
    /// every run again of such a failure as not repeated, with the same fingerprint.
    fn as_run(&self, s: &Schedule) -> Schedule {
        self.with_boot_loops(s).unwrap_or_else(|| s.clone())
    }

    /// The loops that the verdict of `r` names and this worker's boot lacks, when the loop
    /// search is on (Milestone 524, tentative number).
    fn new_loops(&self, r: &RunResult) -> Vec<u64> {
        match self.fresh.as_ref().filter(|f| f.search) {
            Some(f) => new_loops_of(r, &f.loops),
            None => Vec::new(),
        }
    }

    /// Milestone 524 (tentative number): the pool remembers the loops that a run found
    /// ([`AgentEngine::boot_loops`]), in the order of their addresses.
    fn remember(&self, found: &[u64]) {
        let Some(f) = self.fresh.as_ref() else {
            return;
        };
        if let Ok(mut l) = f.engine.boot_loops.lock() {
            if let Some(all) = loops_with(&l, found) {
                *l = all;
            }
        }
    }

    /// Whether the pool's loops ([`AgentEngine::boot_loops`]) hold every address of `l`.
    fn pool_has(&self, l: &[u64]) -> bool {
        self.fresh.as_ref().is_some_and(|f| {
            f.engine
                .boot_loops
                .lock()
                .map(|p| l.iter().all(|a| p.contains(a)))
                .unwrap_or(false)
        })
    }

    /// Milestone 524 (tentative number): a worker whose boot lacks loops that the pool knows
    /// boots again with them, so that the schedule needs no search and no fresh boot.
    fn catch_up(&mut self, tag: &str) -> Result<(), EngineError> {
        let Some(f) = self.fresh.as_ref().filter(|f| f.search) else {
            return Ok(());
        };
        let pool = f
            .engine
            .boot_loops
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default();
        if pool.iter().all(|a| f.loops.contains(a)) {
            return Ok(());
        }
        eprintln!(
            "hydo: {tag}: the pool knows loops that this worker's boot did not count at; the \
             worker boots again with the loop clock at loop={} (Milestone 524)",
            pool.iter()
                .map(|a| format!("{a:x}"))
                .collect::<Vec<_>>()
                .join(",")
        );
        self.reboot()
    }

    /// Milestone 524 (tentative number): this worker's engine ends, and a new boot with the
    /// pool's loops takes its place ([`AgentEngine::start_agent`]). The snapshots of the old
    /// boot go with it. Err: the new boot failed, and the worker has no engine.
    fn reboot(&mut self) -> Result<(), EngineError> {
        let Some(f) = self.fresh.clone() else {
            return Ok(());
        };
        if let Some(old) = self.inner.take() {
            let _ = old.close();
        }
        let w = f.engine.start_agent(&f.spec, &self.errlog)?;
        *self = w;
        Ok(())
    }

    /// Milestone 517 (tentative number): the run of `s` from a fresh boot ([`FreshRun`]), its
    /// files moved under the names of this worker's run `tag`, its result with the tag. None:
    /// the fresh run gave no result (the worker's own result stands). Milestone 524 (tentative
    /// number): the schedule it ran is [`Worker::ran_as`], and the loops its search found go
    /// into the pool's.
    fn fresh_run(&mut self, tag: &str, s: &Schedule) -> Option<RunResult> {
        let f = self.fresh.clone()?;
        let dir = self.outdir.join(format!("{tag}.fresh"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok()?;
        eprintln!(
            "hydo: {tag}: the schedule's loop= is not the worker's boot's, or its run ended as \
             SPIN at a loop of user code that the boot did not count at; running it from a fresh \
             boot with the loop clock there ({s})"
        );
        let spec = BootSpec {
            outdir: dir.clone(),
            ..f.spec.clone()
        };
        let one = f.engine.one_final(&spec, s, &Policy::Schedule);
        move_one_as_run(&dir, tag, &self.outdir);
        let _ = std::fs::remove_dir_all(&dir);
        let (r, ran) = match one {
            Ok((o, ran)) => (o.result?, ran),
            Err(e) => {
                eprintln!("hydo: {tag}: the run from a fresh boot failed: {e}");
                return None;
            }
        };
        let own = loops_of(s);
        let more: Vec<u64> = loops_of(&ran)
            .into_iter()
            .filter(|a| !own.contains(a))
            .collect();
        if f.search {
            self.remember(&more);
        }
        self.ran_as = (ran != *s).then_some(ran);
        let line = r
            .line
            .replacen(&format!("RESULT {} ", r.tag), &format!("RESULT {tag} "), 1);
        RunResult::parse(&line).or(Some(r))
    }

    fn run_once(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        policy: &Policy,
    ) -> Result<RunResult, EngineError> {
        let ran = self.as_run(schedule);
        let (full, eng) = match engine_schedule(&ran, self.cadence) {
            Ok(x) => x,
            Err(e) => return Ok(refused(tag, &unsupported_verdict(&e))),
        };
        if let Err(u) = drive::check(&self.booted.plan, &full) {
            return Ok(refused(tag, &unsupported_verdict(&u.to_string())));
        }
        let prefix = format!("{tag}.");
        let mut d = RunDriver {
            booted: &self.booted,
            schedule: &full,
            policy,
            from: RunFrom::Restored,
            ran: None,
            account: self.taker(tag),
            quiet: self.quiet,
        };
        let r = live(&mut self.inner)?.run_controlled(tag, &eng, &mut d, None)?;
        self.write_account(tag, d.account.take());
        Ok(match d.ran {
            Some(ran) => {
                write_run_files(&self.outdir, tag, &prefix, &ran, None);
                run_result(&r, &ran)
            }
            None => r,
        })
    }

    pub fn booted(&self) -> &Booted {
        &self.booted
    }

    /// The resource account of run `tag` (Milestone 406; None: not taken), after the files of
    /// an earlier run under the tag are gone.
    fn taker(&self, tag: &str) -> Option<crate::resources::Taker> {
        let prefix = format!("{tag}.");
        let _ = std::fs::remove_file(self.outdir.join(crate::resources::file_name(&prefix)));
        let stacks_file = self
            .outdir
            .join(crate::resources::stacks_file_name(&prefix));
        let _ = std::fs::remove_file(&stacks_file);
        let _ = std::fs::remove_file(
            self.outdir
                .join(format!("{prefix}{}", crate::resources::BUDGET_AT_END)),
        );
        self.resources.clone().map(|s| {
            crate::resources::Taker::new(s, self.outdir.join(format!("{tag}.resources.dump")))
                .in_engine(crate::resources::reads_in_engine(self.kind))
                .with_stacks(stacks_file)
                .with_engine_log(self.errlog.clone())
                .with_leaks(self.leaks)
        })
    }

    /// Write run `tag`'s resource account beside its other files.
    fn write_account(&self, tag: &str, t: Option<crate::resources::Taker>) {
        if let Some(t) = t {
            crate::resources::write(&self.outdir, &format!("{tag}."), &t.finish());
        }
    }

    /// [`Worker::run_search`]: see docs/design/state-search.md.
    fn search_once(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        req: &hydo_engine::SearchReq,
    ) -> Result<(RunResult, hydo_engine::SearchRun), EngineError> {
        use hydo_engine::{SearchRun, SearchSnap};
        let ran = self.as_run(schedule);
        let schedule = &ran;
        let (full, eng) = match engine_schedule(schedule, self.cadence) {
            Ok(x) => x,
            Err(e) => return Ok((refused(tag, &unsupported_verdict(&e)), SearchRun::default())),
        };
        if let Err(u) = drive::check(&self.booted.plan, &full) {
            return Ok((
                refused(tag, &unsupported_verdict(&u.to_string())),
                SearchRun::default(),
            ));
        }
        let parent = match &req.branch_from {
            None => None,
            Some(name) => match self.recs.get(name) {
                Some(r) => Some(r.clone()),
                None => {
                    let why = format!("state search: no recording of snapshot {name}");
                    return Ok((
                        refused(tag, &why),
                        SearchRun {
                            invalid: Some(why),
                            ..SearchRun::default()
                        },
                    ));
                }
            },
        };
        if let Some((p, _)) = &parent {
            if let Err(why) = check_branch(&self.booted, &full, p) {
                return Ok((
                    refused(tag, &format!("state search: {why}")),
                    SearchRun {
                        invalid: Some(why),
                        ..SearchRun::default()
                    },
                ));
            }
        }
        let skip = parent.as_ref().map(|(p, _)| p.len() - 1).unwrap_or(0);
        // the names this run may take are free again: their old recordings go
        for n in &req.snap_names {
            self.recs.remove(n);
        }
        let account = branch_account(self.taker(tag), parent.as_ref().map(|(_, a)| a));
        let mut d = SearchDriver {
            booted: &self.booted,
            schedule: &full,
            policy: crate::search::SnapPolicy {
                names: req.snap_names.clone(),
                counts: req.counts.clone(),
                rare: req.rare,
                any_new: req.any_new,
                skip,
                spread: req.spread.clone(),
                ranges: false,
                spacing: 0,
            },
            parent: parent.as_ref().map(|(v, _)| v.as_slice()),
            ran: None,
            stops: Vec::new(),
            features: Vec::new(),
            taken: Vec::new(),
            snap_secs: 0.0,
            account,
        };
        let r = match &req.branch_from {
            Some(name) => live(&mut self.inner)?.resume(tag, name, &mut d, None)?,
            None => live(&mut self.inner)?.run_controlled(tag, &eng, &mut d, None)?,
        };
        self.write_account(tag, d.account.take());
        let (stops, features, taken, ran) = (d.stops, d.features, d.taken, d.ran);
        let (clock, clock0) = crate::search::clock(&stops, skip);
        let mut out = SearchRun {
            features,
            clock,
            clock0,
            ..SearchRun::default()
        };
        for t in &taken {
            self.recs.insert(
                t.name.clone(),
                (Arc::new(stops[..=t.index].to_vec()), t.account.clone()),
            );
            out.snaps.push(SearchSnap {
                name: t.name.clone(),
                stop: t.stop.n,
                at: t.stop.at,
                new: t.new.clone(),
            });
        }
        Ok(match ran {
            Some(ran) => {
                out.ranges = crate::search::ranges(&ran.run.transcript);
                let prefix = format!("{tag}.");
                write_run_files(&self.outdir, tag, &prefix, &ran, None);
                (run_result(&r, &ran), out)
            }
            None => (r, out),
        })
    }
}

/// The files a run left under `<tag>.` in `dir` (the engine's own console, `.agent.log`, left
/// out: a run continued from a snapshot has only the part after it), by name.
fn tag_files(dir: &Path, tag: &str) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let pre = format!("{tag}.");
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            // Milestone 563 (tentative number): the resource account (Milestone 406) and the
            // files read where the engine ended the run are compared too, since a continued
            // run's account goes on from what its parent's had read at the snapshot
            if n.starts_with(&pre) && !n.ends_with(".agent.log") && !n.ends_with(".err") {
                if let Ok(b) = std::fs::read(e.path()) {
                    out.insert(n, b);
                }
            }
        }
    }
    out
}

/// What differs between a run that took or used snapshots and the same schedule's run from S1
/// (`--check-continued`): the RESULT line but for its wall seconds, and the run's files; None
/// when nothing does.
pub fn prefix_differs(
    a: &RunResult,
    b: &RunResult,
    fa: &std::collections::BTreeMap<String, Vec<u8>>,
    fb: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Option<String> {
    let strip = |r: &RunResult| -> String {
        r.line
            .split(' ')
            .filter(|w| !w.starts_with("secs="))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (la, lb) = (strip(a), strip(b));
    if la != lb {
        return Some(format!("RESULT {la:?} against {lb:?} from S1"));
    }
    let names: std::collections::BTreeSet<&String> = fa.keys().chain(fb.keys()).collect();
    let bad: Vec<String> = names
        .into_iter()
        .filter(|n| fa.get(*n) != fb.get(*n))
        .cloned()
        .collect();
    (!bad.is_empty()).then(|| format!("files {}", bad.join(", ")))
}

impl AgentWorker {
    /// [`Worker::run_prefix`] (Milestone 340, docs/design/shrink-snapshots.md).
    fn prefix_once(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        req: &hydo_engine::PrefixReq,
    ) -> Result<(RunResult, hydo_engine::PrefixRun), EngineError> {
        use crate::prefix::{Store, PER_RUN};
        use hydo_engine::PrefixRun;
        let ran = self.as_run(schedule);
        let schedule = &ran;
        let keep = match req.keep {
            0 => crate::prefix::keep(self.kind),
            n => n.min(crate::prefix::keep(self.kind)),
        };
        if self.prefix.len() != keep {
            self.prefix = Store::new(keep);
        }
        let per_run = if req.per_run == 0 {
            PER_RUN
        } else {
            req.per_run
        };
        let (full, eng) = match engine_schedule(schedule, self.cadence) {
            Ok(x) => x,
            Err(e) => return Ok((refused(tag, &unsupported_verdict(&e)), PrefixRun::default())),
        };
        if let Err(u) = drive::check(&self.booted.plan, &full) {
            return Ok((
                refused(tag, &unsupported_verdict(&u.to_string())),
                PrefixRun::default(),
            ));
        }
        let (full_text, eng_text) = (full.to_string(), eng.to_string());
        let parent = if req.continue_ {
            let booted = &self.booted;
            self.prefix.best(&full_text, &eng_text, |rec| {
                check_branch(booted, &full, rec).is_ok()
            })
        } else {
            None
        };
        // Milestone 563 (tentative number): a run with a resource account continues only from a
        // snapshot that kept its run's account up to there
        let parent = parent.filter(|i| {
            self.resources.is_none() || self.prefix.entry(*i).is_some_and(|e| e.account.is_some())
        });
        let slots = if req.take {
            self.prefix.slots_for_run(parent, per_run)
        } else {
            Vec::new()
        };
        let rec = parent.and_then(|i| self.prefix.entry(i).map(|e| (e.rec.clone(), e.clock)));
        let skip = rec.as_ref().map(|(p, _)| p.len() - 1).unwrap_or(0);
        let from = parent.and_then(|i| self.prefix.entry(i).map(|e| e.account.clone()));
        let account = branch_account(self.taker(tag), from.as_ref());
        let mut d = SearchDriver {
            booted: &self.booted,
            schedule: &full,
            policy: crate::search::SnapPolicy {
                names: slots.iter().map(|i| Store::name(*i)).collect(),
                skip,
                ranges: true,
                // a composed workload has a point per round: spread the run's snapshots over them
                spacing: if self.booted.plan.composed() {
                    (self.booted.plan.steps.max(1) as u64).div_ceil(per_run.max(1) as u64 + 1)
                } else {
                    1
                },
                ..crate::search::SnapPolicy::default()
            },
            parent: rec.as_ref().map(|(p, _)| p.as_slice()),
            ran: None,
            stops: Vec::new(),
            features: Vec::new(),
            taken: Vec::new(),
            snap_secs: 0.0,
            account,
        };
        let r = match parent {
            Some(i) => live(&mut self.inner)?.resume(tag, &Store::name(i), &mut d, None),
            None => live(&mut self.inner)?.run_controlled(tag, &eng, &mut d, None),
        };
        let r = match (r, parent) {
            (Ok(r), _) => r,
            // a continuation that failed: that snapshot is no use, and the run goes from S1
            (Err(EngineError::Protocol(why)), Some(i))
                if !EngineError::Protocol(why.clone()).engine_gone() =>
            {
                eprintln!(
                    "hydo: {tag}: continuing from {} failed: {why}",
                    Store::name(i)
                );
                self.prefix.drop_slot(i);
                let r = self.run_with(tag, schedule, &Policy::Schedule)?;
                return Ok((r, PrefixRun::default()));
            }
            (Err(e), _) => return Err(e),
        };
        self.write_account(tag, d.account.take());
        let (stops, taken, ran, snap_secs) = (d.stops, d.taken, d.ran, d.snap_secs);
        if let Some(i) = parent {
            self.prefix.touch(i);
        }
        for t in &taken {
            let Some(i) = slots.iter().copied().find(|i| Store::name(*i) == t.name) else {
                continue;
            };
            let upto = &stops[..=t.index];
            let clock = crate::search::clock(upto, 0).0;
            self.prefix.put(
                i,
                &eng_text,
                Arc::new(upto.to_vec()),
                clock,
                t.account.clone(),
            );
        }
        let mut out = PrefixRun {
            from: parent.map(Store::name),
            skipped: rec.as_ref().map(|(_, c)| *c).unwrap_or(0),
            clock: crate::search::clock(&stops, 0).0,
            taken: taken.len() as u64,
            snap_secs,
            ..PrefixRun::default()
        };
        let result = match ran {
            Some(ran) => {
                let prefix = format!("{tag}.");
                write_run_files(&self.outdir, tag, &prefix, &ran, None);
                run_result(&r, &ran)
            }
            None => r,
        };
        // M130: a SPIN on the Mac engine runs again in the rewind mode, from S1
        if rewind_again(self.kind, &result, schedule, self.spin_rewind).is_some() {
            // run_with runs the plain schedule first and says so before its rewind run
            let r = self.run_with(tag, schedule, &Policy::Schedule)?;
            return Ok((r, PrefixRun::default()));
        }
        if req.check && (parent.is_some() || !taken.is_empty()) {
            let fa = tag_files(&self.outdir, tag);
            let plain = self.run_with(tag, schedule, &Policy::Schedule)?;
            let fb = tag_files(&self.outdir, tag);
            out.checked = true;
            out.differs = prefix_differs(&result, &plain, &fa, &fb);
            return Ok((plain, out));
        }
        Ok((result, out))
    }

    /// [`Worker::prefix_gain`].
    fn gain_of(&mut self, schedule: &Schedule) -> u64 {
        let Ok((full, eng)) = engine_schedule(&self.as_run(schedule), self.cadence) else {
            return 0;
        };
        let booted = &self.booted;
        let (ft, et) = (full.to_string(), eng.to_string());
        let best = self
            .prefix
            .best(&ft, &et, |rec| check_branch(booted, &full, rec).is_ok());
        best.and_then(|i| self.prefix.entry(i).map(|e| e.clock))
            .unwrap_or(0)
    }
}

impl Worker for AgentWorker {
    fn boot_secs(&self) -> f64 {
        self.inner.as_ref().map(|w| w.boot_secs()).unwrap_or(0.0)
    }

    fn held_mib(&self) -> Option<u64> {
        self.inner.as_ref().and_then(|w| w.held_mib())
    }

    fn run(&mut self, tag: &str, schedule: &Schedule) -> Result<RunResult, EngineError> {
        self.run_with(tag, schedule, &Policy::Schedule)
    }

    fn run_search(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        req: &hydo_engine::SearchReq,
    ) -> Result<(RunResult, hydo_engine::SearchRun), EngineError> {
        use hydo_engine::SearchRun;
        self.ran_as = None;
        if self.loops_first(tag, schedule, req.branch_from.is_none())? {
            let r = self.run_with(tag, schedule, &Policy::Schedule)?;
            return Ok((r, SearchRun::default()));
        }
        let (r, sr) = self.search_once(tag, schedule, req)?;
        let found = self.new_loops(&r);
        if !found.is_empty() {
            // Milestone 524 (tentative number): a run of the state search that spun at a loop
            // that the boot lacks runs again as a worker's run does; the snapshots that it took
            // go, because their states came from a run without the loop clock at that loop
            for sn in &sr.snaps {
                self.recs.remove(&sn.name);
            }
            self.remember(&found);
            let r = self.run_with(tag, schedule, &Policy::Schedule)?;
            return Ok((
                r,
                SearchRun {
                    clock: sr.clock,
                    clock0: sr.clock0,
                    ..SearchRun::default()
                },
            ));
        }
        self.ran_as = self.with_boot_loops(schedule);
        Ok((r, sr))
    }

    fn run_prefix(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        req: &hydo_engine::PrefixReq,
    ) -> Result<(RunResult, hydo_engine::PrefixRun), EngineError> {
        use hydo_engine::PrefixRun;
        self.ran_as = None;
        if req.exact {
            if let Some(r) = self.exact_fresh(tag, schedule) {
                return Ok((r, PrefixRun::default()));
            }
        }
        if (!req.exact || !loops_of(schedule).is_empty())
            && self.loops_first(tag, schedule, true)?
        {
            let r = self.run_with(tag, schedule, &Policy::Schedule)?;
            return Ok((r, PrefixRun::default()));
        }
        let (r, pr) = self.prefix_once(tag, schedule, req)?;
        let found = self.new_loops(&r);
        if !found.is_empty() {
            // Milestone 524 (tentative number): a shrink's run that spun at a loop that the boot
            // lacks runs again as a worker's run does
            self.remember(&found);
            let r = self.run_with(tag, schedule, &Policy::Schedule)?;
            return Ok((r, PrefixRun::default()));
        }
        if self.ran_as.is_none() {
            self.ran_as = self.with_boot_loops(schedule);
        }
        Ok((r, pr))
    }

    fn ran_as(&self) -> Option<Schedule> {
        self.ran_as.clone()
    }

    fn run_exact(&mut self, tag: &str, schedule: &Schedule) -> Result<RunResult, EngineError> {
        self.ran_as = None;
        if let Some(r) = self.exact_fresh(tag, schedule) {
            return Ok(r);
        }
        if loops_of(schedule).is_empty() && self.fresh.is_some() {
            // the boot counts at no loop: the schedule's run from S1, without the pool's loops
            let r = self.run_plain(tag, schedule, &Policy::Schedule)?;
            if self.new_loops(&r).is_empty() {
                return Ok(r);
            }
        }
        self.run_with(tag, schedule, &Policy::Schedule)
    }

    fn prefix_gain(&mut self, schedule: &Schedule) -> u64 {
        self.gain_of(schedule)
    }

    fn close(self: Box<Self>) -> Result<(), EngineError> {
        match self.inner {
            Some(w) => w.close(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_checks_from_manifest_sh() {
        // the lines of examples/redis-composed-hist's x86_64 image (M127)
        let sh = concat!(
            "HYDO_CHECK_c0_id='redis.kv_linearizable'\n",
            "HYDO_CHECK_c0_json='{\"history\":\"kv\",\"id\":\"redis.kv_linearizable\",\"initial\":\"nil\",\"model\":\"register\",\"msg\":\"m\",\"type\":\"linearizable\"}'\n",
            "HYDO_CHECK_c0_final='exec '\\''/hydo/checks/linearizable_redis.kv_linearizable'\\'''\n",
            "HYDO_CHECK_c1_id='redis.lists_append'\n",
            "HYDO_CHECK_c1_json='{\"history\":\"log\",\"id\":\"redis.lists_append\",\"type\":\"list-append\"}'\n",
            "HYDO_CHECK_c1_final=''\n",
            "HYDO_CHECKS='c0 c1'\n",
        );
        let h = history_of_manifest_sh(sh);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].id, "redis.kv_linearizable");
        assert!(
            h[0].json.starts_with("{\"history\":\"kv\""),
            "{}",
            h[0].json
        );
        assert_eq!(
            h[0].final_,
            "exec '/hydo/checks/linearizable_redis.kv_linearizable'"
        );
        assert_eq!(h[1].id, "redis.lists_append");
        assert_eq!(h[1].final_, "");
        assert!(history_of_manifest_sh("HYDO_CHECKS=''\n").is_empty());
        assert!(history_of_manifest_sh("").is_empty());
    }

    #[test]
    fn a_checks_file_beside_a_checks_section_is_kept() {
        use crate::schedule::history::HistCheck;
        let hc = |id: &str, json: &str, f: &str| HistCheck {
            id: id.into(),
            json: json.into(),
            final_: f.into(),
        };
        // rqlite's first images (open item 189): the messages check `writes` in hydo.yaml, and
        // `checks/list_append_la` in the folder; manifest.sh has both
        let declared = vec![hc(
            "writes",
            "{\"id\":\"writes\",\"type\":\"messages\"}",
            "drain",
        )];
        let built = vec![
            hc(
                "writes",
                "{\"claims\":[\"no-loss\"],\"id\":\"writes\",\"type\":\"messages\"}",
                "drain",
            ),
            hc(
                "la",
                "{\"history\":\"la\",\"id\":\"la\",\"type\":\"list-append\"}",
                "exec '/hydo/checks/list_append_la'",
            ),
        ];
        let h = merge_history(declared, built.clone());
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].id, "writes");
        assert!(h[0].json.contains("no-loss"), "the built declaration");
        assert_eq!(h[1].id, "la");
        assert_eq!(h[1].final_, "exec '/hydo/checks/list_append_la'");
        // without a check in hydo.yaml the built list is the plan, as before
        assert_eq!(merge_history(vec![], built.clone()).len(), 2);
        // a declared list that names every built check stays as it was
        let only = vec![hc("la", "{\"id\":\"la\"}", "")];
        let h = merge_history(only.clone(), vec![built[1].clone()]);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].json, "{\"id\":\"la\"}");
    }

    /// Milestone 453 (tentative number): a worker's run's files get the names of `hydo run`'s:
    /// the tag's own files keep the tag as `one`, the prefixed ones lose the prefix; another
    /// run's files stay where they are.
    #[test]
    fn a_workers_run_moves_under_the_names_of_a_fresh_boots_run() {
        let d = std::env::temp_dir().join(format!("hydo-move-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (from, to) = (d.join("consoles"), d.join("clean"));
        std::fs::create_dir_all(from.join("first.logs")).unwrap();
        for f in [
            "first.log",
            "first.agent.log",
            "first.recovery.log",
            "first.work.jsonl",
            "first.control.jsonl",
            "first.control.recovery.jsonl",
            "first.resources.json",
            "first.stacks-at-end.json",
            "first.budget-at-end.json",
            "first.logs/db.log",
            "first.agent-events.jsonl",
            "seed-1.log",
        ] {
            std::fs::write(from.join(f), f).unwrap();
        }
        std::fs::write(d.join("boot.jsonl"), "boot").unwrap();
        let n = move_run_as_one(&from, "first", Some(&d.join("boot.jsonl")), &to);
        // the tag's nine files of Milestones 453 and 466, the agent events of Milestone 463 and
        // the summary of a used-up exit budget (Milestone 484, tentative number)
        assert_eq!(n, 11);
        for (name, was) in [
            ("one.log", "first.log"),
            ("one.agent.log", "first.agent.log"),
            ("one.recovery.log", "first.recovery.log"),
            ("one.work.jsonl", "first.work.jsonl"),
            ("control.jsonl", "first.control.jsonl"),
            ("control.recovery.jsonl", "first.control.recovery.jsonl"),
            ("resources.json", "first.resources.json"),
            ("stacks-at-end.json", "first.stacks-at-end.json"),
            ("budget-at-end.json", "first.budget-at-end.json"),
            ("logs/db.log", "first.logs/db.log"),
            // Milestone 463 (tentative number): a failed run's agent events
            ("agent-events.jsonl", "first.agent-events.jsonl"),
            ("control.boot.jsonl", "boot"),
        ] {
            assert_eq!(
                std::fs::read_to_string(to.join(name)).unwrap(),
                was,
                "{name}"
            );
        }
        assert!(from.join("seed-1.log").is_file());
        assert!(!to.join("seed-1.log").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn manifest_sh_values() {
        let sh = "HYDO_X=1\nHYDO_TC='/nix/store/abc-iproute2/bin/tc'\nHYDO_IP=/bin/ip\nHYDO_Q='it'\\''s'\n";
        assert_eq!(
            shell_var(sh, "HYDO_TC").as_deref(),
            Some("/nix/store/abc-iproute2/bin/tc")
        );
        assert_eq!(shell_var(sh, "HYDO_IP").as_deref(), Some("/bin/ip"));
        assert_eq!(shell_var(sh, "HYDO_Q").as_deref(), Some("it's"));
        assert_eq!(shell_var(sh, "HYDO_IPT"), None);
        assert_eq!(shell_var(sh, "HYDO"), None);
    }

    #[test]
    fn cadence_and_ctl() {
        let s: Schedule = "disk=cut | run C=12".parse().unwrap();
        let (full, eng) = engine_schedule(&s, 16).unwrap();
        assert_eq!(full.to_string(), "disk=cut rb=16 | run C=12");
        assert_eq!(eng.to_string(), "disk=cut rb=16 | run");
        let s: Schedule = "rb=16 | run".parse().unwrap();
        assert_eq!(engine_schedule(&s, 16).unwrap().0, s);
        let s: Schedule = "rb=1 | run".parse().unwrap();
        assert!(engine_schedule(&s, 16).is_err());
        let r = RunResult::parse(
            "RESULT a fp=1 wfp=2 secs=0.5 stops=3 typed=1 inh=00aa verdict=HYDO-ORACLE: OK x",
        )
        .unwrap();
        let c = with_ctl(&r, "0123456789abcdef");
        assert_eq!(
            c.line,
            "RESULT a fp=1 wfp=2 secs=0.5 stops=3 typed=1 inh=00aa ctl=0123456789abcdef verdict=HYDO-ORACLE: OK x"
        );
        assert_eq!(c.extra("ctl"), Some("0123456789abcdef"));
    }

    /// Milestone 514 (tentative number): a SPIN at a loop that the engine named runs again with
    /// the address in `loop=`, added to the ones the schedule has, up to 32; nothing else does.
    #[test]
    fn a_spin_at_a_named_loop_runs_again_with_the_loop_clock() {
        let s: Schedule = "disk=none | run P=front@10+2".parse().unwrap();
        let at = |a: u64, phase: &str| {
            RunResult::parse(&format!(
                "RESULT one fp=0000000000000000 wfp=0000000000000000 secs=30.4 stops=7852 \
                 verdict=ERROR {phase}: {}",
                hydo_engine::spin_loop_words(a)
            ))
            .unwrap()
        };
        let again = loop_again(EngineKind::Kvm, &at(0x7fe7_90ba_b39c, "boot"), &s, true)
            .expect("a SPIN at a loop on kvm");
        assert_eq!(
            again.to_string(),
            "disk=none loop=7fe790bab39c | run P=front@10+2"
        );
        let (_, eng) = engine_schedule(&again, 64).unwrap();
        assert_eq!(eng.to_string(), "disk=none loop=7fe790bab39c rb=64 | run");
        // a second loop joins the first; the same loop again, or a third, does not run again
        let two = loop_again(
            EngineKind::Hvm,
            &at(0x5649_cd82_185d, "workload"),
            &again,
            true,
        )
        .expect("a second loop");
        // Milestone 517 (tentative number): in the order of their addresses
        assert_eq!(
            two.to_string(),
            "disk=none loop=5649cd82185d,7fe790bab39c | run P=front@10+2"
        );
        assert!(loop_again(EngineKind::Kvm, &at(0x7fe7_90ba_b39c, "boot"), &again, true).is_none());
        let full = with_loops(
            &s,
            &(1..=hydo_schedule::LOOP_MAX as u64).collect::<Vec<_>>(),
        );
        assert!(loop_again(EngineKind::Kvm, &at(0x1000, "check"), &full, true).is_none());
        // off, on hvx, a plain SPIN or another verdict: not again
        assert!(loop_again(EngineKind::Kvm, &at(0x1000, "boot"), &s, false).is_none());
        assert!(loop_again(EngineKind::Hvx, &at(0x1000, "boot"), &s, true).is_none());
        for v in [
            format!("ERROR boot: {}", hydo_engine::SPIN_WORDS),
            format!("ERROR workload: {}", hydo_engine::SPIN_COUNTER_WORDS),
            "HYDO-ORACLE: OK invariants=2 held".to_string(),
        ] {
            let r = RunResult::parse(&format!("RESULT a fp=1 wfp=2 secs=0 verdict={v}")).unwrap();
            assert!(loop_again(EngineKind::Kvm, &r, &s, true).is_none(), "{v}");
        }
        // with_loops takes the token out again
        assert_eq!(with_loops(&two, &[]).to_string(), s.to_string());
        // Milestone 517 (tentative number): a run that found several loops adds them all at once
        let several = RunResult::parse(&format!(
            "RESULT one fp=0 wfp=0 secs=1 verdict=ERROR workload: {}",
            hydo_engine::spin_loops_words(&[0x30, 0x7fe7_90ba_b39c, 0x10])
        ))
        .unwrap();
        assert_eq!(
            loop_again(EngineKind::Kvm, &several, &again, true)
                .unwrap()
                .to_string(),
            "disk=none loop=10,30,7fe790bab39c | run P=front@10+2"
        );
        assert_eq!(loops_with(&[1, 2], &[2, 1]), None);
        assert_eq!(loops_with(&[], &[5, 3]), Some(vec![3, 5]));
    }

    /// Milestone 517 (tentative number): a worker's run that ended as a SPIN at a loop that its
    /// boot did not count at names the new loops; a SPIN at the boot's own loops, or another
    /// verdict, names none. Milestone 524 (tentative number): the schedule that the worker ran
    /// has the boot's loops, and `hydo run` records the loops of its run again.
    #[test]
    fn a_workers_spin_at_a_new_loop_names_the_new_loops() {
        let s: Schedule = "disk=none | run C=4".parse().unwrap();
        let r = |v: String| {
            RunResult::parse(&format!("RESULT a fp=1 wfp=2 secs=0 verdict={v}")).unwrap()
        };
        let new = r(format!(
            "ERROR workload: {}",
            hydo_engine::spin_loops_words(&[0x4010b8, 0x7f00])
        ));
        assert_eq!(new_loops_of(&new, &[0x7f00]), vec![0x4010b8]);
        assert_eq!(new_loops_of(&new, &[]), vec![0x4010b8, 0x7f00]);
        assert!(new_loops_of(&new, &[0x4010b8, 0x7f00]).is_empty());
        assert!(new_loops_of(&r("HYDO-ORACLE: OK x".into()), &[]).is_empty());
        assert!(new_loops_of(
            &r(format!("ERROR workload: {}", hydo_engine::SPIN_WORDS)),
            &[]
        )
        .is_empty());
        assert_eq!(
            with_loops(&s, &[0x7f00, 0x4010b8]).to_string(),
            "disk=none loop=7f00,4010b8 | run C=4"
        );
        let out = "hvmx: x\nhydo: the run ended as SPIN; ran it again with the loop clock at the \
                   loop the engine named (disk=none loop=210254 | run C=4)\nhydo: the run ended \
                   as SPIN; ran it again with the loop clock at the loop the engine named \
                   (disk=none loop=210254,410254 | run C=4)\nRESULT one fp=1 wfp=2 secs=1 \
                   verdict=HYDO-ORACLE: OK\n";
        assert_eq!(ran_again_loops(out), Some(vec![0x210254, 0x410254]));
        assert_eq!(
            ran_again_loops("hydo: the run ended as SPIN; ran it again in the engine's rewind mode (disk=none spin=rewind | run)\n"),
            None
        );
        assert_eq!(
            ran_again_loops("RESULT one fp=1 wfp=2 secs=1 verdict=OK\n"),
            None
        );
        // the fresh run's files take the worker run's names
        let d = std::env::temp_dir().join(format!("hydo-move-fresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (from, to) = (d.join("f"), d.join("c"));
        std::fs::create_dir_all(from.join("logs")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        for f in [
            "one.log",
            "control.jsonl",
            "resources.json",
            "one.engine.err",
        ] {
            std::fs::write(from.join(f), f).unwrap();
        }
        std::fs::write(to.join("w3.log"), "the SPIN's").unwrap();
        assert_eq!(move_one_as_run(&from, "w3", &to), 5);
        for (name, was) in [
            ("w3.log", "one.log"),
            ("w3.control.jsonl", "control.jsonl"),
            ("w3.resources.json", "resources.json"),
            ("w3.engine.err", "one.engine.err"),
        ] {
            assert_eq!(
                std::fs::read_to_string(to.join(name)).unwrap(),
                was,
                "{name}"
            );
        }
        assert!(to.join("w3.logs").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// M130: on hvm a run that ended as SPIN at a counter loop is run again with `spin=rewind`
    /// (hvmx cannot re-run a controlled run itself); nothing else is: another engine, another
    /// verdict, a schedule already in the rewind mode, and (Milestone 449) a SPIN at which the
    /// engine proved no loop.
    #[test]
    fn a_spin_on_hvm_runs_again_in_rewind_mode() {
        let s: Schedule = "disk=none | run P=front@10+2".parse().unwrap();
        let counter = hydo_engine::SPIN_COUNTER_WORDS;
        let spin = RunResult::parse(&format!(
            "RESULT one fp=0000000000000000 wfp=0000000000000000 secs=0.0 stops=208 typed=19 \
             inh=855549cd692f7247 verdict=ERROR workload: {counter}"
        ))
        .unwrap();
        let again = rewind_again(EngineKind::Hvm, &spin, &s, true).expect("a SPIN on hvm");
        assert_eq!(
            again.to_string(),
            "disk=none spin=rewind | run P=front@10+2"
        );
        // the engine's form keeps the token (the cadence after it), the controller drives it
        let (full, eng) = engine_schedule(&again, 64).unwrap();
        assert_eq!(
            full.to_string(),
            "disk=none spin=rewind rb=64 | run P=front@10+2"
        );
        assert_eq!(eng.to_string(), "disk=none spin=rewind rb=64 | run");
        for phase in ["check", "recovery"] {
            let r = RunResult::parse(&format!(
                "RESULT a fp=1 wfp=2 secs=0 verdict=ERROR {phase}: {counter}"
            ))
            .unwrap();
            assert!(
                rewind_again(EngineKind::Hvm, &r, &s, true).is_some(),
                "{phase}"
            );
            // Milestone 449: no loop proven (the engine's words before), not again
            let r = RunResult::parse(&format!(
                "RESULT a fp=1 wfp=2 secs=0 verdict=ERROR {phase}: {}",
                hydo_engine::SPIN_WORDS
            ))
            .unwrap();
            for kind in [EngineKind::Hvm, EngineKind::Kvm] {
                assert!(rewind_again(kind, &r, &s, true).is_none(), "{phase}");
            }
        }
        assert!(rewind_again(EngineKind::Hvx, &spin, &s, true).is_none());
        // the KVM engine's rewind mode (M161)
        assert_eq!(
            rewind_again(EngineKind::Kvm, &spin, &s, true).map(|s| s.to_string()),
            Some("disk=none spin=rewind | run P=front@10+2".to_string())
        );
        assert!(rewind_again(EngineKind::Kvm, &spin, &s, false).is_none());
        assert!(rewind_again(EngineKind::Hvm, &spin, &again, true).is_none());
        for v in [
            "HYDO-ORACLE: OK invariants=2 held",
            "HYDO-ORACLE: VIOLATION [x] out: SPIN (guest loops without exits",
            "ERROR workload: exit budget exhausted",
        ] {
            let r = RunResult::parse(&format!("RESULT a fp=1 wfp=2 secs=0 verdict={v}")).unwrap();
            assert!(rewind_again(EngineKind::Hvm, &r, &s, true).is_none(), "{v}");
        }
    }

    /// M128: an agent image's plan has the parameter values the image was built with (its
    /// `/etc/hydo/params`), as the shell image's compiled manifest.sh has; before, the gRPC demo's
    /// `/bin/orderd serve --mode {{mode}}` was started literally and exited.
    #[test]
    fn params_are_the_images() {
        let text = "name: p\nparams:\n  mode: buggy\nservices:\n  - name: s\n    cmd: /bin/s --mode {{mode}}\n    ready: /bin/true\nworkload:\n  steps: 2\n  run: echo {{mode}}\ninvariants:\n  - id: i\n    cmd: /bin/true\n";
        let built = hydo_manifest::parse_params_file("mode=fixed\n");
        let p = plan_of_embedded_params(text, None, &built).unwrap();
        assert_eq!(p.services[0].cmd, "/bin/s --mode fixed");
        assert_eq!(p.workload_run.trim(), "echo fixed");
        // the defaults when the image says nothing (hydo-build substitutes them too)
        let p = plan_of_embedded_params(text, None, &[]).unwrap();
        assert_eq!(p.services[0].cmd, "/bin/s --mode buggy");
        // without params: the reading is plan_of_embedded's
        let plain = text.replace("params:\n  mode: buggy\n", "");
        assert_eq!(
            plan_of_embedded_params(&plain, None, &built).unwrap(),
            plan_of_embedded(&plain, None).unwrap()
        );
    }

    /// M128: the HYDO-HIST records a workload prints on /dev/console reach `<tag>.log`, before
    /// the report lines of the stop that saw them (on a shell image the history checkers read
    /// them from the console; on the agent image they were only in `<tag>.agent.log`).
    #[test]
    fn console_text_keeps_the_guests_own_lines() {
        use crate::transcript::{Header, Record};
        let mut t = Transcript::new(Header {
            controller: "schedule".into(),
            conversation: "run".into(),
            schedule: None,
            cadence: "rb=64".into(),
            start: "resume".into(),
        });
        let rep = |n: u64, line: &str| Record::Report {
            n,
            by: "schedule".into(),
            line: line.into(),
        };
        t.records.push(rep(3, "hydo-ob: command: run"));
        t.records.push(Record::Note {
            n: 3,
            by: "schedule".into(),
            line: "note".into(),
        });
        t.records.push(rep(9, "hydo-ob: workload steps 0..2 rc=0"));
        t.records.push(rep(12, "HYDO-ORACLE: OK"));
        let console = vec![
            (5, "HYDO-HIST {\"p\":0}".to_string()),
            (9, "HYDO-HIST {\"p\":1}".to_string()),
            (14, "late line".to_string()),
        ];
        assert_eq!(
            console_text(&t, &console),
            "hydo-ob: command: run\nnote\nHYDO-HIST {\"p\":0}\nHYDO-HIST {\"p\":1}\n\
             hydo-ob: workload steps 0..2 rc=0\nHYDO-ORACLE: OK\nlate line\n"
        );
        assert_eq!(console_text(&t, &[]), report_text(&t));
    }

    /// Milestone 379: the KVM engine runs a service of `clock: own` only on an image of
    /// `guest.kernel: containers`, and the refusal names the key and the services.
    #[test]
    fn own_clocks_on_kvm_need_the_kernels_for_containers() {
        let text = "name: c\nservices:\n  - name: n1\n    cmd: /bin/n\n    ready: /bin/true\n    clock: own\n  - name: n2\n    cmd: /bin/n\n    ready: /bin/true\n  - name: n3\n    cmd: /bin/n\n    ready: /bin/true\n    clock: own\nworkload:\n  steps: 2\n  run: /bin/true\ninvariants:\n  - id: i\n    cmd: /bin/true\n";
        let p = plan_of_embedded(text, None).unwrap();
        let why = kvm_own_clock_refusal(&p, None).expect("refused without the variant");
        assert!(why.starts_with("services: n1, n3: clock: own"), "{why}");
        assert!(why.contains("guest.kernel: containers"), "{why}");
        assert_eq!(kvm_own_clock_refusal(&p, Some("containers")), None);
        let plain = text.replace("    clock: own\n", "");
        let p = plan_of_embedded(&plain, None).unwrap();
        assert_eq!(kvm_own_clock_refusal(&p, None), None);
    }
}
