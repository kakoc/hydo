//! `hydo ci run` (docs/design/ci.md sections 6.1, 7.2, 8.4): one command, the same on a laptop and
//! in every CI system.
//!
//! 1. Settings: flags, then `hydo/ci.yaml`, then the CI system's variables (src/ci/env.rs), then
//!    git (the commit, the base: `--base`, GitLab's diff base, or the merge base with the target
//!    branch).
//! 2. The image: its input key (src/ci/inputkey.rs) names it in the image cache
//!    (`$HYDO_HOME/ci/images/<key>/`); a hit skips the `build:` command and `hydo build`.
//! 3. The exploration of this commit's image with the mode's budget (a fixed seed range, so that
//!    base and head explore the same schedules).
//! 4. The base: its findings from `--base-run` (its recorded `ci-run.json`), or by exploring the
//!    base commit's image (built in a `git worktree` of the base commit, or taken from the cache)
//!    with the same budget; when both images are the same bytes, the base's findings are this
//!    commit's.
//! 5. Every finding is decided by replay, never by absence: a finding of this commit replayed on
//!    the base's image (passes: `new`; fails the same way: `pre-existing`), a finding of the base
//!    replayed here (passes: `fixed`; fails the same way: `present`; otherwise: `changed`), a
//!    schedule that is refused or gives no result: `unverified` (or `new`, when the base refuses
//!    a schedule of this commit: it lacks what the schedule names). For a new finding, the two
//!    replays are compared with `hydo diff`.
//! 6. The saved regressions replayed on this commit's image.
//! 7. `ci-run.json`, `report.md`, `junit.xml`, and the exit status: 0 passed, 1 failed by the
//!    policy (`fail_on`), 2 not completed (every `hydo: ` stop in this command exits 2).

use super::{env, history, inputkey, key, report, seeds};
use crate::ctx::{abspath, die, take, Ctx, Platform, DIE_CODE};
use crate::runs;
use hydo_manifest::ci::{CiConfig, FailOn};
use hydo_results::{
    ci_state, CiArtifacts, CiBase, CiBudget, CiCoverage, CiFinding, CiHydo, CiImage,
    CiNondeterminism, CiOutcome, CiProject, CiProperties, CiRegressionCounts, CiReplay, CiRun,
    CiStaleAcceptance, CiSummary, CiSystem, Exploration,
};
use report::wall;

/// The part of a budget kept for the replays and the saved regressions after the explorations.
const RESERVE: f64 = 0.15;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Every value of `--NAME VALUE` (repeatable flags).
fn take_all(args: &mut Vec<String>, flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(v) = take(args, flag) {
        out.push(v);
    }
    out
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

/// `git -C dir <args>`'s trimmed output, when it succeeds.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The checked-out branch of a directory's repository (None for a detached head).
pub fn git_branch_name(dir: &Path) -> Option<String> {
    git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).filter(|b| b != "HEAD")
}

/// A finding accepted by an entry of `hydo/known-findings.yaml`: reported as accepted, with the
/// state it would have had.
pub(crate) fn accept(f: &mut CiFinding, a: &hydo_manifest::known_findings::Accepted) {
    f.accepted = Some(hydo_results::CiAccepted {
        reason: a.reason.clone(),
        who: a.who.clone().unwrap_or_default(),
        date: a.date.clone(),
        state: f.state.clone(),
    });
    f.state = ci_state::ACCEPTED.into();
}

fn sha_of(p: &Path) -> Option<String> {
    hydo_engine::image::sha256_file(p).ok()
}

/// The image `hydo build` wrote into `dir` (one file with this platform's image suffix).
fn image_in(ctx: &Ctx, dir: &Path) -> Option<PathBuf> {
    let suffix = match ctx.platform {
        Platform::Linux => "-disk.img",
        Platform::Mac => "-arm64.cpio.gz",
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(suffix))
        })
        .collect();
    found.sort();
    (found.len() == 1).then(|| found.remove(0))
}

/// An image a CI run uses.
struct Built {
    path: PathBuf,
    ci: CiImage,
}

/// The project's manifest and its `name`.
fn manifest_of(project: &Path, cfg: &CiConfig) -> PathBuf {
    project.join(cfg.manifest.as_deref().unwrap_or("hydo/hydo.yaml"))
}

fn project_name(manifest: &Path) -> String {
    std::fs::read_to_string(manifest)
        .ok()
        .and_then(|t| hydo_manifest::parse_text(&t, &manifest.display().to_string(), false).ok())
        .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .unwrap_or_else(|| "project".into())
}

/// The `build:` command in the project's directory.
fn run_build(project: &Path, cmd: &str, label: &str) -> Result<(), String> {
    println!("hydo ci: {label}: {cmd}");
    let st = std::process::Command::new("sh")
        .args(["-c", cmd])
        .current_dir(project)
        .status()
        .map_err(|e| format!("{label}: cannot run the build command {cmd:?}: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!(
            "{label}: the build command {cmd:?} failed ({st}) in {}",
            project.display()
        ))
    }
}

/// The image of the project in `project`: from the image cache by its input key, or built (the
/// `build:` command, then `hydo build`) and put into the cache.
fn ensure_image(
    ctx: &Ctx,
    project: &Path,
    cfg: &CiConfig,
    sets: &[(String, String)],
    cache: &Path,
    label: &str,
) -> Result<Built, String> {
    let manifest = manifest_of(project, cfg);
    if !manifest.is_file() {
        return Err(format!("{label}: no {}", manifest.display()));
    }
    let arch = match ctx.platform {
        Platform::Linux => "x86_64",
        Platform::Mac => "arm64",
    };
    let build_cmd = cfg.build.as_deref();
    let mut ran_build = false;
    // without declared inputs the build command's outputs are hashed, so it runs first
    if let (Some(c), true) = (build_cmd, cfg.inputs.is_empty()) {
        run_build(project, c, label)?;
        ran_build = true;
    }
    let opts = hydo_manifest::LoadOptions {
        arch: arch.into(),
        sets: sets.to_vec(),
        onboard_dir: ctx.onboard(),
        ..Default::default()
    };
    let loaded = match hydo_manifest::load(&manifest, &opts) {
        Ok(l) => l,
        Err(_) if build_cmd.is_some() && !ran_build => {
            run_build(project, build_cmd.unwrap_or_default(), label)?;
            ran_build = true;
            hydo_manifest::load(&manifest, &opts)
                .map_err(|e| format!("{label}: {}: {e}", manifest.display()))?
        }
        Err(e) => return Err(format!("{label}: {}: {e}", manifest.display())),
    };
    let mut srcs = Vec::new();
    inputkey::src_paths(&loaded.manifest.data, &mut srcs);
    let hydo_id = format!(
        "{} {}",
        hydo_image::hydo_version(),
        hydo_image::hydo_commit().unwrap_or("-")
    );
    let (lines, ik) = inputkey::input_key(&inputkey::Inputs {
        hydo: hydo_id,
        arch,
        sets,
        manifest: &manifest,
        project,
        srcs: &srcs,
        inputs: &cfg.inputs,
        built_here: build_cmd.is_some(),
    });
    let images = cache.join("images");
    let dir = images.join(&ik);
    if let Some(img) = image_in(ctx, &dir) {
        println!("hydo ci: {label}: image {ik} from the image cache");
        return Ok(Built {
            ci: CiImage {
                input_key: Some(ik),
                sha256: sha_of(&img),
                reused: true,
                given: false,
                path: Some(img.display().to_string()),
                ..CiImage::default()
            },
            path: img,
        });
    }
    if let (Some(c), false) = (build_cmd, ran_build) {
        run_build(project, c, label)?;
    }
    let tmp = images.join(format!(".{ik}.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let mut bargs = vec![
        manifest.display().to_string(),
        "--out".to_string(),
        tmp.display().to_string(),
    ];
    for (k, v) in sets {
        bargs.push("--set".into());
        bargs.push(format!("{k}={v}"));
    }
    println!("hydo ci: {label}: hydo build {}", bargs.join(" "));
    let rc = crate::build::cmd_build(ctx, &bargs);
    if rc != 0 {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("{label}: hydo build failed (status {rc})"));
    }
    let _ = std::fs::write(tmp.join("input-key.txt"), lines.join("\n") + "\n");
    if std::fs::rename(&tmp, &dir).is_err() {
        // another job put the same image there first: the same bytes
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let img = image_in(ctx, &dir)
        .ok_or_else(|| format!("{label}: hydo build wrote no image into {}", dir.display()))?;
    Ok(Built {
        ci: CiImage {
            input_key: Some(ik),
            sha256: sha_of(&img),
            reused: false,
            given: false,
            path: Some(img.display().to_string()),
            ..CiImage::default()
        },
        path: img,
    })
}

/// An image given ready-made (`--image`, `--base-image`).
fn given(p: &str) -> Built {
    let path = abspath(Path::new(p));
    if !path.is_file() {
        die(&format!("no such image: {p}"));
    }
    Built {
        ci: CiImage {
            input_key: None,
            sha256: sha_of(&path),
            reused: false,
            given: true,
            path: Some(path.display().to_string()),
            ..CiImage::default()
        },
        path,
    }
}

/// The recorded runs whose seconds per seed a budget from history averages, at most.
const MEASURED_RUNS: usize = 10;

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// What a budget from history chose (M286).
#[derive(Clone, Debug, Default, PartialEq)]
struct ChosenSeeds {
    /// The seeds to explore, when the count came from the history.
    seeds: Option<String>,
    /// `history` or `range` (`CiBudget::seeds_from`).
    from: Option<String>,
    per_seed: Option<f64>,
    runs: Option<u64>,
    /// What the run prints.
    said: String,
}

/// The first seeds of `range` that fit into `left` seconds, by the measured seconds per seed of
/// this commit's exploration and, when the base is explored too, of the base's.
fn choose_seeds(
    left: f64,
    range: &str,
    base_explored: bool,
    m: Option<&history::Measured>,
    sharded: bool,
) -> ChosenSeeds {
    let Some((lo, hi)) = hydo_manifest::ci::parse_seeds(range) else {
        return ChosenSeeds::default();
    };
    if sharded {
        return ChosenSeeds {
            from: Some("range".into()),
            runs: Some(0),
            said: "budget from history: a shard keeps its part of the range and the time limit \
                   (the shards of one run must split one range)"
                .into(),
            ..ChosenSeeds::default()
        };
    }
    let Some(m) = m else {
        return ChosenSeeds {
            from: Some("range".into()),
            runs: Some(0),
            said: format!(
                "budget from history: no recorded run of this engine, strategy and options \
                 measured the seconds per seed, so the run explores the range {range} with the \
                 time limit"
            ),
            ..ChosenSeeds::default()
        };
    };
    let per = m.head_per_seed
        + if base_explored {
            m.base_per_seed.unwrap_or(m.head_per_seed)
        } else {
            0.0
        };
    let fit = if per > 0.0 {
        // the rule of hydo stats' estimate (Milestone 336) with one measured second per seed
        hydo_explore::stats::fit_count(left, per)
    } else {
        hi - lo + 1
    };
    let n = fit.clamp(1, hi - lo + 1);
    let seeds = format!("{lo}-{}", lo + n - 1);
    ChosenSeeds {
        said: format!(
            "budget from history: {:.0} s left at {per:.1} s per seed{} ({} recorded {}): {n} of \
             the {} seeds of {range}, seeds {seeds}",
            left.max(0.0),
            if base_explored {
                " (this commit and the base)"
            } else {
                ""
            },
            m.runs,
            if m.runs == 1 { "run" } else { "runs" },
            hi - lo + 1
        ),
        seeds: Some(seeds),
        from: Some("history".into()),
        per_seed: Some(round1(per)),
        runs: Some(m.runs),
    }
}

/// What one CI run explores.
#[derive(Clone)]
struct Plan {
    seeds: String,
    strategy: String,
    options: Vec<String>,
    workers: Option<u64>,
    /// `hydo explore --time-limit`: seconds from the explorer's start.
    time_limit: Option<f64>,
}

/// The exploration of `image` into `dir` (in this process, as `hydo explore`).
fn explore(
    ctx: &Ctx,
    image: &Path,
    p: &Plan,
    dir: &Path,
    label: &str,
) -> Result<Exploration, String> {
    let _ = std::fs::remove_dir_all(dir);
    let mut a = vec![
        "--image".to_string(),
        image.display().to_string(),
        "--seeds".into(),
        p.seeds.clone(),
        "--strategy".into(),
        p.strategy.clone(),
        "--out".into(),
        dir.display().to_string(),
    ];
    if let Some(w) = p.workers {
        a.push("--workers".into());
        a.push(w.to_string());
    }
    if let Some(l) = p.time_limit {
        a.push("--time-limit".into());
        a.push(format!("{l:.1}"));
    }
    a.extend(p.options.iter().cloned());
    println!("hydo ci: {label}: hydo explore {}", a.join(" "));
    let rc = crate::delegated::explore_with(ctx, &a, false);
    match hydo_results::read_dir(dir) {
        Ok(hydo_results::Results::Exploration { doc: Some(d), .. }) => Ok(*d),
        _ => Err(format!(
            "{label}: the exploration wrote no {} (status {rc})",
            dir.join(hydo_results::EXPLORATION_DOC).display()
        )),
    }
}

/// Every finding key a run gives: its verdict's, and each new error kind's.
fn run_keys(run: &hydo_results::Run) -> Vec<String> {
    let mut k: Vec<String> = key::of_verdict(&run.verdict.text, &run.findings)
        .map(|x| vec![x.2])
        .unwrap_or_default();
    for f in run.findings_of(hydo_results::kind::ERROR_LOG) {
        if f.status == hydo_results::status::NEW {
            k.push(key::key(hydo_results::kind::ERROR_LOG, &f.id));
        }
    }
    k
}

/// The fault class of each route (minimal schedule) of an exploration's findings.
pub(crate) type RouteClasses = BTreeMap<String, String>;

/// One finding (by key) of an exploration, the failures that were not deterministic, and the
/// fault class of each route.
pub(crate) fn findings_of(
    doc: &Exploration,
) -> (Vec<CiFinding>, Vec<CiNondeterminism>, RouteClasses) {
    let mut by: BTreeMap<String, CiFinding> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut nondet = Vec::new();
    let mut classes = RouteClasses::new();
    let mut add = |by: &mut BTreeMap<String, CiFinding>,
                   order: &mut Vec<String>,
                   kind: String,
                   title: String,
                   k: String,
                   minimal: &str,
                   fp: Option<String>,
                   class: &str,
                   repro: Option<String>,
                   not_shrunk: bool| {
        let f = by.entry(k.clone()).or_insert_with(|| {
            order.push(k.clone());
            CiFinding {
                key: k,
                kind,
                title,
                minimal: minimal.to_string(),
                fp,
                repro,
                // Milestone 387: the schedule is a failing run's, not a shrunk one
                not_shrunk: not_shrunk.then_some(true),
                ..CiFinding::default()
            }
        });
        if !f.schedules.iter().any(|s| s == minimal) {
            f.schedules.push(minimal.to_string());
            classes.insert(minimal.to_string(), class.to_string());
        }
        if !class.is_empty() && !f.classes.iter().any(|c| c == class) {
            f.classes.push(class.to_string());
        }
    };
    for f in &doc.failures {
        if !f.reproduced {
            nondet.push(CiNondeterminism {
                schedule: f.run.schedule.clone(),
                fp: f.run.fingerprints.fp.clone(),
                rerun_fps: f
                    .reproductions
                    .iter()
                    .filter_map(|r| r.fp.clone())
                    .collect(),
            });
        }
    }
    for s in &doc.shrinks {
        let fp: Vec<String> = s
            .confirmations
            .iter()
            .filter_map(|c| c.fp.clone())
            .collect();
        if !s.identical && fp.len() > 1 {
            nondet.push(CiNondeterminism {
                schedule: s.minimal.clone(),
                fp: fp[0].clone(),
                rerun_fps: fp[1..].to_vec(),
            });
            continue;
        }
        let verdict = s
            .confirmations
            .first()
            .and_then(|c| c.verdict.clone())
            .or_else(|| s.min_verdict.clone())
            .unwrap_or_else(|| s.verdict.clone());
        let fails: Vec<hydo_results::Finding> = doc
            .failures
            .iter()
            .find(|f| f.signature == s.signature)
            .map(|f| f.run.findings.clone())
            .unwrap_or_default();
        if let Some((kind, title, k)) = key::of_verdict(&verdict, &fails) {
            // Milestone 531 (tentative number): the class of the minimal schedule, the route, when
            // the shrink names it: a failure found with a failing disk whose minimal schedule has
            // a working disk is not the disk's
            let class = s
                .min_class
                .as_deref()
                .filter(|c| !c.is_empty())
                .unwrap_or(&s.class);
            add(
                &mut by,
                &mut order,
                kind,
                title,
                k,
                &s.minimal,
                fp.first().cloned(),
                class,
                s.repro_command.clone(),
                false,
            );
        }
    }
    // a failure whose signature was not shrunk keeps its own schedule
    for f in doc.failures.iter().filter(|f| f.reproduced) {
        if let Some((kind, title, k)) = key::of_verdict(&f.run.verdict.text, &f.run.findings) {
            if !by.contains_key(&k) {
                add(
                    &mut by,
                    &mut order,
                    kind,
                    title,
                    k,
                    &f.run.schedule,
                    Some(f.run.fingerprints.fp.clone()),
                    f.run.class.as_deref().unwrap_or(""),
                    None,
                    true,
                );
            }
        }
    }
    if let Some(ek) = &doc.error_kinds {
        for k in ek.kinds.iter().filter(|k| k.new) {
            let minimal = k
                .shrink
                .as_ref()
                .map(|s| s.minimal.clone())
                .or_else(|| k.first_new.as_ref().map(|f| f.schedule.clone()))
                .unwrap_or_else(|| k.first_schedule.clone());
            add(
                &mut by,
                &mut order,
                hydo_results::kind::ERROR_LOG.into(),
                format!("[{}] {}", k.service, k.template),
                key::key(hydo_results::kind::ERROR_LOG, &k.signature),
                &minimal,
                None,
                "",
                None,
                k.shrink.is_none(),
            );
        }
    }
    (
        order.into_iter().filter_map(|k| by.remove(&k)).collect(),
        nondet,
        classes,
    )
}

/// Give each error-log finding of an exploration without classes the classes of the first runs
/// in which its kind was new (`events`, the exploration's `events.jsonl`), so that a kind seen
/// only with a failing disk says so (Milestone 531 for `hydo findings record`, Milestone 533 for
/// `hydo ci run`; both tentative numbers). A run without a class leaves them unknown.
pub(crate) fn error_kind_classes(
    found: &mut [CiFinding],
    doc: &Exploration,
    events: Option<&hydo_results::Stream>,
) {
    let kinds = crate::htmlreport::error_kind_classes(events);
    for f in found
        .iter_mut()
        .filter(|f| f.kind == hydo_results::kind::ERROR_LOG && f.classes.is_empty())
    {
        let sig = doc.error_kinds.as_ref().and_then(|ek| {
            ek.kinds
                .iter()
                .find(|k| key::key(hydo_results::kind::ERROR_LOG, &k.signature) == f.key)
                .map(|k| k.signature.clone())
        });
        if let Some(c) = sig.and_then(|s| kinds.get(&s)).filter(|c| !c.contains("")) {
            f.classes = c.iter().cloned().collect();
        }
    }
}

/// The event stream of an exploration directory, when it has one.
fn events_in(dir: &Path) -> Option<hydo_results::Stream> {
    let p = dir.join(hydo_results::EVENTS);
    p.is_file()
        .then(|| hydo_results::reader::read_events(&p).ok())
        .flatten()
}

/// Whether a finding was seen only with a failing disk ([`hydo_explore::advice::only_failing_disk`])
/// and the run does not fail on such findings (Milestone 533, tentative number): it is reported
/// under its own heading and never fails the run.
pub fn disk_only(r: &CiRun, f: &CiFinding) -> bool {
    !r.outcome.fail_on_failing_disk && hydo_explore::advice::only_failing_disk(&f.classes)
}

/// Replays of minimal schedules, numbered in one directory.
struct Replayer<'a> {
    ctx: &'a Ctx,
    dir: PathBuf,
    out: &'a Path,
    n: u64,
}

impl Replayer<'_> {
    /// One schedule from a fresh boot on `image`: the replay record and every finding key it gave.
    fn run(&mut self, b: &Built, on: &str, sched: &str) -> (CiReplay, Vec<String>, PathBuf) {
        self.n += 1;
        let dir = self.dir.join(format!("{:03}-{on}", self.n));
        let _ = std::fs::remove_dir_all(&dir);
        let rel = dir
            .strip_prefix(self.out)
            .unwrap_or(&dir)
            .display()
            .to_string();
        println!("hydo ci: replay on the {on}'s image: {sched}");
        let mut r = CiReplay {
            on: on.into(),
            schedule: sched.into(),
            dir: Some(rel),
            ..CiReplay::default()
        };
        let keys = match runs::try_run_to_dir(
            self.ctx,
            &b.path,
            b.ci.sha256.clone(),
            sched,
            &dir,
            &runs::RunOpts::default(),
        ) {
            Err(w) => {
                println!("hydo ci:   refused: {w}");
                r.refused = Some(w);
                Vec::new()
            }
            Ok(None) => {
                println!("hydo ci:   no result (engine.log in {})", dir.display());
                Vec::new()
            }
            Ok(Some(run)) => {
                println!("hydo ci:   {}", run.verdict.text);
                r.verdict = Some(run.verdict.text.clone());
                r.fp = Some(run.fingerprints.fp.clone());
                let k = run_keys(&run);
                r.key = k.first().cloned();
                k
            }
        };
        (r, keys, dir)
    }
}

/// `hydo diff`'s first judged difference of two run directories (A the base, B this change), in
/// one sentence; `diff.json` and `diff.txt` written into `into`.
fn diff_line(base: &Path, head: &Path, into: &Path) -> Option<String> {
    let a = crate::diff::load(base).ok()?;
    let b = crate::diff::load(head).ok()?;
    let d = crate::diff::diff(&a, &b);
    let _ = std::fs::create_dir_all(into);
    let _ = crate::diff::write(into, &d);
    let o = d.first_outcome.as_ref().or(d.first.as_ref())?;
    let what = o.details.first().cloned().or_else(|| {
        o.lines.first().map(|l| {
            format!(
                "{} {}",
                if l.a.is_some() {
                    "only on the base:"
                } else {
                    "only in this change:"
                },
                l.text
            )
        })
    })?;
    let after = o
        .lines
        .iter()
        .find_map(|l| l.after.clone())
        .map(|a| format!(", after `{}`", a.replace('`', "'")))
        .unwrap_or_default();
    Some(format!(
        "the first difference in what the checks judge ({} level{after}) is `{}` (A is the \
         base, B this change)",
        o.level,
        what.replace('`', "'")
    ))
}

/// The summary's state counts and the outcome by the policy (`fail_on`).
pub fn decide(r: &mut CiRun) {
    let mut states: BTreeMap<String, u64> = BTreeMap::new();
    for f in &r.findings {
        *states.entry(f.state.clone()).or_default() += 1;
    }
    r.summary.states = states;
    r.summary.findings = r
        .findings
        .iter()
        .filter(|f| f.state != ci_state::FIXED)
        .count() as u64;
    // Milestone 360: a regression of other build parameters did not run here; it is no replay
    // and no regression as expected (`report.md` and `junit.xml` name it as left out)
    let ran = || r.regressions.iter().filter(|g| !runs::left_out(g));
    r.summary.regressions = CiRegressionCounts {
        replayed: ran().count() as u64,
        as_expected: ran().filter(|g| g.as_expected).count() as u64,
    };
    let on = |s: &str| r.outcome.fail_on.iter().any(|f| f == s);
    let mut by = Vec::new();
    // Milestone 533 (tentative number): a finding seen only with a failing disk fails the run only
    // with --fail-on-failing-disk, as with hydo explore --fail-on
    let mut disk = Vec::new();
    for f in &r.findings {
        if on(&f.state) {
            let line = format!("{} finding {}", f.state, f.title);
            if disk_only(r, f) {
                disk.push(line);
            } else {
                by.push(line);
            }
        }
    }
    r.outcome.failing_disk = disk;
    if on("regression") {
        for g in r.regressions.iter().filter(|g| !g.as_expected) {
            by.push(format!("regression {} not as expected", g.name));
        }
    }
    if r.outcome.exit < 2 {
        r.outcome.exit = if by.is_empty() { 0 } else { 1 };
    }
    r.outcome.failed_by = by;
}

/// What the first runs drew, and the property table's reach.
pub(crate) fn coverage(doc: &Exploration, dir: &Path) -> (CiCoverage, u64) {
    let mut c = CiCoverage::default();
    let mut runs = 0;
    if let Ok(hydo_results::Results::Exploration {
        events: Some(ev), ..
    }) = hydo_results::read_dir(dir)
    {
        for r in ev.runs() {
            runs += 1;
            if r.role.as_deref() == Some(hydo_results::role::FIRST) {
                key::count_faults(&r.schedule, &mut c.faults, &mut c.services);
            }
        }
    }
    if let Some(t) = &doc.properties {
        let declared = t.properties.iter().filter(|p| p.declared).count() as u64;
        let not: Vec<String> = t
            .properties
            .iter()
            .filter(|p| p.status == hydo_results::status::NOT_EXERCISED)
            .map(|p| p.id.clone())
            .collect();
        c.properties = Some(CiProperties {
            declared,
            reached: t
                .properties
                .iter()
                .filter(|p| p.passes + p.fails > 0)
                .count() as u64,
            not_exercised: not,
        });
    }
    (c, runs)
}

/// The base commit's checkout (a detached `git worktree`), removed when dropped.
struct BaseCheckout {
    repo: PathBuf,
    path: PathBuf,
}

impl Drop for BaseCheckout {
    fn drop(&mut self) {
        let _ = git(
            &self.repo,
            &[
                "worktree",
                "remove",
                "--force",
                &self.path.display().to_string(),
            ],
        );
        let _ = git(&self.repo, &["worktree", "prune"]);
    }
}

fn checkout_base(
    project: &Path,
    commit: &str,
    out: &Path,
) -> Result<(BaseCheckout, PathBuf), String> {
    let top = git(project, &["rev-parse", "--show-toplevel"])
        .ok_or_else(|| format!("{} is not in a git repository", project.display()))?;
    let top = PathBuf::from(top);
    let rel = abspath(project)
        .strip_prefix(abspath(&top))
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let path = out.join("base-src");
    if path.exists() {
        let _ = git(
            &top,
            &["worktree", "remove", "--force", &path.display().to_string()],
        );
        let _ = std::fs::remove_dir_all(&path);
        let _ = git(&top, &["worktree", "prune"]);
    }
    let st = std::process::Command::new("git")
        .arg("-C")
        .arg(&top)
        .args(["worktree", "add", "--detach", "--force"])
        .arg(&path)
        .arg(commit)
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("git worktree add: {e}"))?;
    if !st.success() {
        return Err(format!(
            "cannot check out the base commit {commit} (git worktree add failed; a shallow \
             clone needs the base commit fetched: fetch-depth 0, or git fetch origin <base>)"
        ));
    }
    let proj = path.join(rel);
    Ok((BaseCheckout { repo: top, path }, proj))
}

pub fn cmd_run(ctx: &Ctx, argv: &[String]) -> i32 {
    DIE_CODE.store(2, Ordering::Relaxed);
    hydo_explore::DIE_CODE.store(2, Ordering::Relaxed);
    hydo_explore::NO_REFUSAL.store(true, Ordering::Relaxed);
    let t0 = Instant::now();
    // the run's own start, for the history page (Milestone 301: it showed the record's time)
    let started = super::history::utc_now();
    let mut args = argv.to_vec();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{}", super::HELP);
        return 0;
    }
    let project = abspath(Path::new(
        &take(&mut args, "--project").unwrap_or_else(|| ".".into()),
    ));
    let out = abspath(Path::new(
        &take(&mut args, "--out").unwrap_or_else(|| "hydo-ci".into()),
    ));
    let config = take(&mut args, "--config");
    let mode_flag = take(&mut args, "--mode");
    let commit_flag = take(&mut args, "--commit");
    let base_flag = take(&mut args, "--base");
    let base_branch_flag = take(&mut args, "--base-branch");
    let change_flag = take(&mut args, "--change");
    let base_run = take(&mut args, "--base-run");
    let image_flag = take(&mut args, "--image");
    let base_image_flag = take(&mut args, "--base-image");
    let backend_flag = take(&mut args, "--backend");
    let seeds_flag = take(&mut args, "--seeds");
    let strategy_flag = take(&mut args, "--strategy");
    let options_flag = take_all(&mut args, "--option");
    let workers_flag = take(&mut args, "--workers");
    let fail_on_flag = take(&mut args, "--fail-on");
    let cache_flag = take(&mut args, "--cache");
    let set_flags = take_all(&mut args, "--set");
    let budget_flag = take(&mut args, "--budget");
    let shard_flag = take(&mut args, "--shard");
    let seeds_from_flag = take(&mut args, "--seeds-from");
    // paths of the caller's directory (the run works in the project's)
    let known_flag = take(&mut args, "--known").map(|k| abspath(Path::new(&k)));
    let history_flag = take(&mut args, "--history").map(|h| abspath(Path::new(&h)));
    let no_base = take_flag(&mut args, "--no-base");
    let failing_disk_flag = take_flag(&mut args, "--fail-on-failing-disk");
    if !args.is_empty() {
        die(&format!(
            "ci run: unknown arguments {:?} (hydo ci --help)",
            args.join(" ")
        ));
    }
    if !project.is_dir() {
        die(&format!(
            "ci run: no project directory {}",
            project.display()
        ));
    }
    let cienv = env::from_process();

    // the CI settings
    let cfg_path = config
        .as_ref()
        .map(|c| abspath(Path::new(c)))
        .unwrap_or_else(|| project.join(hydo_manifest::ci::DEFAULT_PATH));
    let cfg = if cfg_path.is_file() {
        let t = std::fs::read_to_string(&cfg_path)
            .unwrap_or_else(|e| die(&format!("{}: {e}", cfg_path.display())));
        hydo_manifest::ci::parse(&t, &cfg_path.display().to_string())
            .unwrap_or_else(|e| die(&e.message))
    } else if config.is_some() {
        die(&format!("no such file: {}", cfg_path.display()))
    } else {
        CiConfig::default()
    };
    if let Err(e) = std::env::set_current_dir(&project) {
        die(&format!("{}: {e}", project.display()));
    }

    // the engine: --backend, HYDO_BACKEND, ci.yaml's engine, else the platform's CI default
    let backend = backend_flag
        .or_else(|| ctx.config.kvm.backend.clone())
        .or_else(|| cfg.engine.clone())
        .unwrap_or_else(|| match ctx.platform {
            Platform::Linux => "kvm".into(),
            Platform::Mac => "hvm".into(),
        });
    let kvm = match (ctx.platform, backend.as_str()) {
        (Platform::Linux, "kvm") => true,
        (Platform::Linux, "hvx") => false,
        (Platform::Mac, "hvm") => false,
        (p, b) => die(&format!(
            "the engine {b} does not run on {} (kvm or hvx on Linux, hvm on a Mac)",
            if p == Platform::Mac { "a Mac" } else { "Linux" }
        )),
    };
    let ctx = Ctx {
        platform: ctx.platform,
        root: ctx.root.clone(),
        config: ctx.config.clone(),
        kvm,
        // `hydo ci run` has chosen the engine above (flag, HYDO_BACKEND, ci.yaml or the
        // platform's CI default), so a replay never switches to a recorded one.
        backend_chosen: true,
        cargo_installed: ctx.cargo_installed,
        checkout: ctx.checkout.clone(),
    };

    // the mode and the budget
    let trigger = cienv.trigger.clone().unwrap_or_else(|| {
        if base_flag.is_some() {
            "pull_request".into()
        } else {
            "manual".into()
        }
    });
    let mode = mode_flag.unwrap_or_else(|| {
        match trigger.as_str() {
            "pull_request" => "pr",
            "schedule" => "nightly",
            _ => "push",
        }
        .into()
    });
    if !matches!(mode.as_str(), "pr" | "push" | "nightly") {
        die(&format!("--mode {mode}: expected pr, push or nightly"));
    }
    let b = cfg.budget(&mode);
    let plan = Plan {
        seeds: seeds_flag
            .or(b.seeds.clone())
            .unwrap_or_else(|| "1-50".into()),
        strategy: strategy_flag
            .or(b.strategy.clone())
            .unwrap_or_else(|| "process".into()),
        options: if options_flag.is_empty() {
            b.options.clone()
        } else {
            options_flag
        },
        workers: workers_flag
            .map(|w| w.parse().unwrap_or_else(|_| die(&format!("--workers {w}"))))
            .or(b.workers),
        time_limit: None,
    };
    let Some((lo, hi)) = hydo_manifest::ci::parse_seeds(&plan.seeds) else {
        die(&format!(
            "--seeds {}: expected a range like 1-200",
            plan.seeds
        ))
    };
    // --shard I/N: the I-th of N contiguous parts of the range (src/ci/seeds.rs)
    let range = plan.seeds.clone();
    let mut plan = plan;
    let shard = shard_flag.map(|s| {
        let (i, n) = seeds::parse_shard(&s)
            .unwrap_or_else(|| die(&format!("--shard {s}: expected I/N with 1 <= I <= N")));
        let (a, b) = seeds::shard_of(lo, hi, i, n).unwrap_or_else(|| {
            die(&format!(
                "--shard {s}: the range {range} has fewer than {n} seeds"
            ))
        });
        plan.seeds = format!("{a}-{b}");
        (i, n)
    });
    let seeds_from = seeds_from_flag.or(b.seeds_from.clone());
    if let Some(s) = seeds_from.as_deref() {
        if !matches!(s, "range" | "history") {
            die(&format!("--seeds-from {s}: expected range or history"));
        }
    }
    let from_history = seeds_from.as_deref() == Some("history");
    let budget_s: Option<f64> = budget_flag.or(b.budget.clone()).map(|d| {
        hydo_manifest::ci::parse_duration(&d).unwrap_or_else(|| {
            die(&format!(
                "--budget {d}: expected a duration like 10m, 90s or 1h30m"
            ))
        })
    });
    if from_history && budget_s.is_none() {
        die("--seeds-from history: the seed count is made from a time budget; give --budget (or budget: in hydo/ci.yaml)");
    }
    if from_history && history_flag.is_none() {
        die("--seeds-from history: the seconds per seed come from the history store; give --history DIR");
    }
    let known_given = known_flag.is_some();
    let known_path =
        known_flag.unwrap_or_else(|| project.join(hydo_manifest::known_findings::DEFAULT_PATH));
    let accepted_list = if known_path.is_file() {
        let t = std::fs::read_to_string(&known_path)
            .unwrap_or_else(|e| die(&format!("{}: {e}", known_path.display())));
        hydo_manifest::known_findings::parse(&t, &known_path.display().to_string())
            .unwrap_or_else(|e| die(&e.message))
    } else if known_given {
        die(&format!("no such file: {}", known_path.display()))
    } else {
        hydo_manifest::known_findings::KnownFindings::default()
    };
    let fail_on: Vec<String> = match fail_on_flag {
        Some(f) => f
            .split(',')
            .map(|w| {
                FailOn::parse(w.trim())
                    .unwrap_or_else(|| die(&format!("--fail-on: {w:?} is not a state")))
                    .word()
                    .to_string()
            })
            .collect(),
        None => cfg.fail_on().iter().map(|f| f.word().to_string()).collect(),
    };
    let mut sets: BTreeMap<String, String> = cfg.set.clone();
    for s in &set_flags {
        let (k, v) = s
            .split_once('=')
            .unwrap_or_else(|| die(&format!("--set {s}: expected KEY=VALUE")));
        sets.insert(k.into(), v.into());
    }
    let sets: Vec<(String, String)> = sets.into_iter().collect();
    let cache = cache_flag
        .map(|c| abspath(Path::new(&c)))
        .unwrap_or_else(|| ctx.config.cli.cache.home.join("ci"));

    // the commits
    let commit = commit_flag
        .or(cienv.commit.clone())
        .or_else(|| git(&project, &["rev-parse", "HEAD"]));
    let branch = cienv
        .branch
        .clone()
        .or_else(|| git(&project, &["rev-parse", "--abbrev-ref", "HEAD"]))
        .filter(|b| b != "HEAD");
    // `--base main` names a branch too: the base branch, when nothing else names one
    let base_branch = base_branch_flag.or(cienv.base_branch.clone()).or_else(|| {
        let r = base_flag.as_deref()?;
        let name = r.strip_prefix("origin/").unwrap_or(r);
        [
            format!("refs/heads/{name}"),
            format!("refs/remotes/origin/{name}"),
        ]
        .iter()
        .any(|x| git(&project, &["rev-parse", "--verify", "--quiet", x]).is_some())
        .then(|| name.to_string())
    });
    let resolve = |r: &str| {
        git(
            &project,
            &["rev-parse", "--verify", &format!("{r}^{{commit}}")],
        )
    };
    let base_commit: Option<String> = if no_base {
        None
    } else if let Some(r) = &base_flag {
        Some(resolve(r).unwrap_or_else(|| die(&format!("--base {r}: not a commit here"))))
    } else if mode == "pr" {
        cienv.base_commit.clone().or_else(|| {
            let b = base_branch.as_deref()?;
            let tip = resolve(&format!("origin/{b}")).or_else(|| resolve(b))?;
            git(&project, &["merge-base", "HEAD", &tip])
        })
    } else {
        None
    };
    let _ = std::fs::create_dir_all(&out);
    println!(
        "hydo ci: project {} at {}, mode {mode}, engine {}, base {}",
        project.display(),
        commit.as_deref().unwrap_or("(no commit)"),
        ctx.backend_name(),
        base_commit.as_deref().unwrap_or("none")
    );
    // the history store: the ledger of the pull request's target branch, or of this run's branch
    let hist = history_flag.as_ref().map(|d| {
        let br = base_branch
            .clone()
            .filter(|_| mode == "pr")
            .or(branch.clone())
            .unwrap_or_else(|| die("--history: this run names no branch (give --base-branch)"));
        let pname = project_name(&manifest_of(&project, &cfg));
        let h = history::load(d, &d.display().to_string(), &pname, &br).unwrap_or_else(|e| die(&e));
        let s = h.summary();
        println!(
            "hydo ci: history {}: branch {br}, {} open and {} fixed findings",
            d.display(),
            s.open,
            s.fixed
        );
        h
    });

    // this commit's image and its exploration
    let manifest = manifest_of(&project, &cfg);
    let head = match &image_flag {
        Some(p) => given(p),
        None => ensure_image(&ctx, &project, &cfg, &sets, &cache, "this commit")
            .unwrap_or_else(|e| die(&e)),
    };

    // the base: its image (before any exploration, so that a budget knows whether the base is
    // explored too), and its findings
    let mut base = CiBase {
        branch: base_branch.clone(),
        commit: base_commit.clone(),
        findings_from: "none".into(),
        ..CiBase::default()
    };
    let mut _checkout = None;
    let base_img: Option<Built> = if no_base {
        base.missing = Some("--no-base".into());
        None
    } else if let Some(p) = &base_image_flag {
        Some(given(p))
    } else if let Some(c) = &base_commit {
        match checkout_base(&project, c, &out).and_then(|(co, proj)| {
            let r = ensure_image(&ctx, &proj, &cfg, &sets, &cache, "the base");
            _checkout = Some(co);
            r
        }) {
            Ok(b) => Some(b),
            Err(e) => {
                println!("hydo ci: no base image: {e}");
                base.missing = Some(e);
                None
            }
        }
    } else {
        base.missing = Some(if mode == "pr" {
            "no base commit (give --base, or run in a pull request)".into()
        } else {
            format!("a {mode} run has no base unless --base is given")
        });
        None
    };
    drop(_checkout.take());

    // this commit's exploration, within the budget: the base is explored over the same seeds
    // afterwards (unless its findings come from its run or its image is this one), and the
    // replays and regressions need time too, so the exploration gets its share of what is left
    let same_image = base_img
        .as_ref()
        .is_some_and(|bi| bi.ci.sha256.is_some() && bi.ci.sha256 == head.ci.sha256);
    let base_explored = base_run.is_none() && base_img.is_some() && !same_image;
    // budgets from history (M286): the first seeds of the range that fit, by the seconds per
    // seed the store's recorded runs of the same engine, strategy and options measured
    let mut chosen = ChosenSeeds::default();
    if let (true, Some(total), Some(store)) = (from_history, budget_s, history_flag.as_ref()) {
        let left = total * (1.0 - RESERVE) - t0.elapsed().as_secs_f64();
        let pname = project_name(&manifest_of(&project, &cfg));
        let m = history::measured(
            store,
            &pname,
            &backend,
            &plan.strategy,
            &plan.options,
            MEASURED_RUNS,
        )
        .unwrap_or_else(|e| die(&e));
        chosen = choose_seeds(
            left,
            &plan.seeds,
            base_explored,
            m.as_ref(),
            shard.is_some(),
        );
        println!("hydo ci: {}", chosen.said);
        if let Some(sd) = &chosen.seeds {
            plan.seeds = sd.clone();
        }
    }
    if let Some(total) = budget_s {
        let left = total * (1.0 - RESERVE) - t0.elapsed().as_secs_f64();
        let share = if base_explored { left / 2.0 } else { left };
        plan.time_limit = Some(share.max(1.0));
        println!(
            "hydo ci: budget {}: {:.0} s left, {:.0} s for this commit's exploration{}",
            wall(total),
            left.max(0.0),
            share.max(1.0),
            if base_explored {
                " and as much for the base's"
            } else {
                ""
            }
        );
    }
    let explore_dir = out.join("explore");
    let te = Instant::now();
    let doc =
        explore(&ctx, &head.path, &plan, &explore_dir, "this commit").unwrap_or_else(|e| die(&e));
    let explore_s = te.elapsed().as_secs_f64();
    let (mut found, nondet, route_class) = findings_of(&doc);
    // Milestone 533 (tentative number): the error kinds' classes, so that a kind seen only with a
    // failing disk is reported and decided as such
    error_kind_classes(&mut found, &doc, events_in(&explore_dir).as_ref());
    for f in &mut found {
        f.source = Some("explored".into());
    }
    let (cov, nruns) = coverage(&doc, &explore_dir);
    // what the budget let this commit explore: the base explores exactly the same seeds
    let tl = doc.summary.time_limit.clone();
    let partial = tl.as_ref().is_some_and(|t| t.cut);
    let completed_seeds = tl
        .as_ref()
        .map(|t| t.explored_seeds.clone().unwrap_or_default());
    let base_plan = Plan {
        seeds: completed_seeds
            .clone()
            .filter(|_| partial)
            .unwrap_or_else(|| plan.seeds.clone()),
        time_limit: None,
        ..plan.clone()
    };

    let mut base_findings: Vec<CiFinding> = Vec::new();
    let mut base_explore = None;
    let mut base_explore_s = None;
    if let Some(f) = &base_run {
        let r = super::read_ci_run(Path::new(f)).unwrap_or_else(|e| die(&e));
        base.ci_run = Some(r.id.clone());
        if base.commit.is_none() {
            base.commit = r.commit.clone();
        }
        base_findings = r
            .findings
            .into_iter()
            .filter(|f| f.state != ci_state::FIXED)
            .collect();
        base.findings_from = "base-run".into();
        base.missing = None;
    } else if let Some(bi) = &base_img {
        base.missing = None;
        base.findings_from = "explored".into();
        if same_image {
            println!("hydo ci: the base's image is this commit's (the same bytes): its findings are the same");
            base_findings = found.clone();
        } else if partial && completed_seeds.as_deref() == Some("") {
            println!("hydo ci: the budget let this commit explore no seed: the base explores none either");
        } else {
            let d = out.join("base-explore");
            let tb = Instant::now();
            let bdoc =
                explore(&ctx, &bi.path, &base_plan, &d, "the base").unwrap_or_else(|e| die(&e));
            base_explore_s = Some(round1(tb.elapsed().as_secs_f64()));
            base_findings = findings_of(&bdoc).0;
            error_kind_classes(&mut base_findings, &bdoc, events_in(&d).as_ref());
            base_explore = Some("base-explore/exploration.json".to_string());
        }
    }
    base.image = base_img.as_ref().map(|b| b.ci.clone());

    // every finding decided by replay
    let mut rp = Replayer {
        ctx: &ctx,
        dir: out.join("replays"),
        out: &out,
        n: 0,
    };
    let base_by_key: BTreeMap<String, CiFinding> = base_findings
        .iter()
        .map(|f| (f.key.clone(), f.clone()))
        .collect();
    let known = base.findings_from != "none";
    for f in &mut found {
        let on_base = base_by_key.get(&f.key);
        // the routes (minimal schedules) to replay on the base: all of a key the base does not
        // have; of a key it has, those it did not find (two causes with one message are one
        // key, and replay keeps each route honest: docs/design/ci.md section 4.2)
        let mut routes: Vec<String> = f
            .schedules
            .iter()
            .filter(|s| on_base.is_none_or(|b| !b.schedules.contains(s)))
            .cloned()
            .collect();
        // a route of a fault class the base's finding does not have first: it is the one this
        // change is likely to explain (a stable sort keeps the exploration's order otherwise)
        routes.sort_by_key(|s| {
            let c = route_class.get(s).map(String::as_str).unwrap_or("");
            on_base.is_some_and(|b| b.classes.iter().any(|x| x == c))
        });
        let Some(bi) = base_img.as_ref().filter(|_| !routes.is_empty()) else {
            let (state, proof) = match (on_base, known) {
                (Some(_), _) => (ci_state::PRESENT, format!("base-{}", base.findings_from)),
                (None, true) => (ci_state::NEW, "base-run".to_string()),
                (None, false) => (ci_state::NEW, "no-base".to_string()),
            };
            f.state = state.into();
            f.proof = Some(proof);
            continue;
        };
        let (mut fails, mut refused, mut no_result) = (false, 0, 0);
        let mut passed: Option<(String, PathBuf, &str)> = None;
        let mut other: Option<(String, PathBuf)> = None;
        for s in routes.iter().take(3) {
            let (r, keys, bdir) = rp.run(bi, "base", s);
            if r.refused.is_some() {
                refused += 1;
            } else if r.verdict.is_none() {
                no_result += 1;
            } else if keys.contains(&f.key) {
                fails = true;
            } else if keys.is_empty() {
                passed = Some((s.clone(), bdir, "base-replay-ok"));
            } else if other.is_none() {
                other = Some((s.clone(), bdir));
            }
            f.replays.push(r);
            if passed.is_some() {
                break;
            }
        }
        let tried = routes.len().min(3);
        // a key the base has: its exploration found it (a replay of this route there may also
        // have failed the same way)
        let present_proof = if fails {
            "base-replay-fails".to_string()
        } else {
            format!("base-{}", base.findings_from)
        };
        let (state, proof) = if let Some((s, bdir, proof)) = passed {
            // a route the base does not fail on: this change introduced it
            f.minimal = s.clone();
            let (h, _, hdir) = rp.run(&head, "head", &s);
            f.replays.push(h);
            let into = rp.dir.join(format!("diff-{:03}", rp.n));
            f.diff = diff_line(&bdir, &hdir, &into);
            (ci_state::NEW, proof)
        } else if let (Some((s, bdir)), None) = (other.clone(), on_base) {
            // the base fails this schedule too, with another finding: the change changed how
            // it fails, it did not make it fail
            f.minimal = s.clone();
            let (h, _, hdir) = rp.run(&head, "head", &s);
            f.replays.push(h);
            let into = rp.dir.join(format!("diff-{:03}", rp.n));
            f.diff = diff_line(&bdir, &hdir, &into);
            (ci_state::CHANGED, "base-replay-other")
        } else if on_base.is_some() {
            (ci_state::PRESENT, present_proof.as_str())
        } else if fails {
            (ci_state::PRE_EXISTING, "base-replay-fails")
        } else if refused == tried {
            // the base lacks what the schedule names (a new service, a new fault point)
            (ci_state::NEW, "base-refused")
        } else {
            let _ = no_result;
            (ci_state::UNVERIFIED, "base-replay-no-result")
        };
        f.state = state.into();
        f.proof = Some(proof.into());
    }
    let head_keys: BTreeSet<String> = found.iter().map(|f| f.key.clone()).collect();
    // the history store's open findings of the branch that neither exploration found: replayed
    // here like the base's (docs/design/ci.md section 6.1: the ledger is a regression suite that
    // maintains itself)
    let base_keys: BTreeSet<String> = base_findings.iter().map(|f| f.key.clone()).collect();
    let from_history: Vec<CiFinding> = hist
        .as_ref()
        .map(|h| {
            h.open()
                .into_iter()
                .filter(|f| !head_keys.contains(&f.key) && !base_keys.contains(&f.key))
                .collect()
        })
        .unwrap_or_default();
    let mut gone = Vec::new();
    let replay_these: Vec<(CiFinding, &str)> = base_findings
        .iter()
        .filter(|b| !head_keys.contains(&b.key))
        .map(|b| (b.clone(), "base"))
        .chain(from_history.into_iter().map(|f| (f, "history")))
        .collect();
    for (b, source) in replay_these {
        let mut g = b;
        g.source = Some(source.into());
        g.replays.clear();
        g.diff = None;
        let mut scheds = g.schedules.clone();
        if scheds.is_empty() {
            scheds.push(g.minimal.clone());
        }
        let (mut same, mut other, mut ok, mut not_run) = (false, false, 0, 0);
        for s in &scheds {
            let (r, keys, _) = rp.run(&head, "head", s);
            if r.verdict.is_none() {
                not_run += 1;
            } else if keys.contains(&g.key) {
                same = true;
            } else if keys.is_empty() {
                ok += 1;
            } else {
                other = true;
            }
            g.replays.push(r);
        }
        let paired = found.iter().any(|h| {
            h.state == ci_state::CHANGED
                && g.replays.iter().any(|r| {
                    r.key.as_deref() == Some(h.key.as_str()) && h.schedules.contains(&r.schedule)
                })
        });
        if other && paired {
            // the same pair of verdicts is already reported from this change's side
            continue;
        }
        let (mut state, mut proof) = if same {
            (ci_state::PRESENT, "head-replay-fails")
        } else if other {
            (ci_state::CHANGED, "head-replay-other")
        } else if not_run == 0 && ok > 0 {
            (ci_state::FIXED, "head-replay-ok")
        } else {
            (ci_state::UNVERIFIED, "head-not-replayed")
        };
        if state == ci_state::FIXED && source == "history" {
            // the history may be older than the base: fixed by this change only when the base
            // still fails it the same way
            if let Some(bi) = base_img.as_ref() {
                let (r, keys, _) = rp.run(bi, "base", &g.minimal);
                let base_fails = keys.contains(&g.key);
                g.replays.push(r);
                if !base_fails {
                    println!(
                        "hydo ci: {} (open in the history) passes on the base too: not this change's",
                        g.title
                    );
                    continue;
                }
                proof = "head-replay-ok-base-fails";
            }
        }
        if state == ci_state::FIXED && partial {
            // a run its budget cut short never calls a finding fixed (docs/design/ci.md 7.3)
            state = ci_state::UNVERIFIED;
            proof = "head-replay-ok-partial";
        }
        g.state = state.into();
        g.proof = Some(proof.into());
        gone.push(g);
    }
    // a new finding failing on a schedule a fixed one named: probably one finding, renamed
    for f in found.iter_mut().filter(|f| f.state == ci_state::NEW) {
        if let Some(g) = gone.iter().find(|g| {
            g.state == ci_state::FIXED && g.schedules.iter().any(|s| f.schedules.contains(s))
        }) {
            f.renamed_from = Some(g.title.clone());
        }
    }
    found.extend(gone);

    // reappeared: recorded fixed on the branch, failing again here, and the base passes it
    if let Some(h) = &hist {
        for f in found
            .iter_mut()
            .filter(|f| f.state == ci_state::NEW && f.source.as_deref() == Some("explored"))
        {
            if let Some(at) = h.fixed_at(&f.key) {
                f.state = ci_state::REAPPEARED.into();
                f.fixed_at = Some(at);
            }
        }
    }

    // accepted findings (hydo/known-findings.yaml): reported, never failing; an entry this run
    // did not find is replayed with its schedule, to tell whether the entry can go
    let mut stale = Vec::new();
    for a in &accepted_list.accepted {
        let stale_of = |why: &str, replay: Option<CiReplay>| CiStaleAcceptance {
            key: a.key.clone(),
            title: a.title.clone().unwrap_or_default(),
            reason: a.reason.clone(),
            why: why.into(),
            replay,
        };
        if let Some(f) = found.iter_mut().find(|f| f.key == a.key) {
            if f.state == ci_state::FIXED {
                stale.push(stale_of(
                    "replay-ok",
                    f.replays.iter().rev().find(|r| r.on == "head").cloned(),
                ));
            } else {
                accept(f, a);
            }
            continue;
        }
        let Some(s) = a.schedule.as_deref() else {
            stale.push(stale_of("not-replayed", None));
            continue;
        };
        let (r, keys, _) = rp.run(&head, "head", s);
        if keys.contains(&a.key) {
            let mut f = CiFinding {
                key: a.key.clone(),
                kind: a.key.split(':').nth(1).unwrap_or("invariant").to_string(),
                title: a
                    .title
                    .clone()
                    .or_else(|| r.verdict.as_deref().map(hydo_explore::report::sig_key))
                    .unwrap_or_default(),
                state: ci_state::PRESENT.into(),
                proof: Some("accepted-replay-fails".into()),
                minimal: s.to_string(),
                schedules: vec![s.to_string()],
                fp: r.fp.clone(),
                replays: vec![r],
                source: Some("accepted".into()),
                ..CiFinding::default()
            };
            accept(&mut f, a);
            found.push(f);
        } else if r.verdict.is_some() && keys.is_empty() {
            stale.push(stale_of("replay-ok", Some(r)));
        } else if r.verdict.is_some() {
            stale.push(stale_of("replay-other", Some(r)));
        } else {
            stale.push(stale_of("not-replayed", Some(r)));
        }
    }

    // the saved regressions (with shards, the first shard replays them: they are the same runs
    // on every shard)
    let regressions = if shard.is_none_or(|(i, _)| i == 1) {
        runs::replay_regressions(&ctx, &head.path, &out.join("regressions"))
    } else {
        println!(
            "hydo ci: shard {}: the first shard replays the saved regressions",
            plan.seeds
        );
        Vec::new()
    };

    let mut r = CiRun {
        id: format!(
            "{}:{}",
            cienv.system,
            cienv
                .run_id
                .clone()
                .unwrap_or_else(|| crate::ctx::strftime("%Y%m%dT%H%M%S"))
        ),
        started: Some(started.clone()),
        ci: CiSystem {
            name: cienv.system.clone(),
            run_id: cienv.run_id.clone(),
            run_url: cienv.run_url.clone(),
        },
        project: CiProject {
            name: project_name(&manifest),
            dir: git(&project, &["rev-parse", "--show-prefix"])
                .map(|p| p.trim_end_matches('/').to_string())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| ".".into()),
            manifest: manifest
                .strip_prefix(&project)
                .unwrap_or(&manifest)
                .display()
                .to_string(),
            manifest_sha256: sha_of(&manifest),
        },
        trigger,
        commit,
        branch,
        change: change_flag.or(cienv.change.clone()),
        base: if no_base { None } else { Some(base) },
        hydo: CiHydo {
            version: hydo_image::hydo_version().to_string(),
            commit: hydo_image::hydo_commit().map(str::to_string),
            epoch: hydo_image::EPOCH,
        },
        engine: doc.engine.clone(),
        image: CiImage {
            set: sets.iter().map(|(k, v)| format!("{k}={v}")).collect(),
            ..head.ci.clone()
        },
        budget: CiBudget {
            mode,
            seeds: plan.seeds.clone(),
            strategy: plan.strategy.clone(),
            options: plan.options.clone(),
            time_limit_s: budget_s,
            completed_seeds: completed_seeds
                .clone()
                .or_else(|| shard.map(|_| plan.seeds.clone())),
            planned: tl
                .as_ref()
                .map(|t| t.planned)
                .or_else(|| shard.map(|_| doc.summary.schedules)),
            completed: tl
                .as_ref()
                .map(|t| t.explored)
                .or_else(|| shard.map(|_| doc.summary.schedules)),
            partial,
            shard: shard.map(|(i, n)| format!("{i}/{n}")),
            range: shard
                .map(|_| range.clone())
                .or_else(|| chosen.seeds.as_ref().map(|_| range.clone())),
            explore_s: Some(round1(explore_s)),
            base_explore_s,
            seeds_from: chosen.from.clone(),
            seconds_per_seed: chosen.per_seed,
            measured_runs: chosen.runs,
        },
        summary: CiSummary {
            runs: nruns,
            failures: doc.summary.failures,
            vacuous_passes: doc.summary.vacuous_passes.unwrap_or(0),
            replays: rp.n,
            ..CiSummary::default()
        },
        coverage: cov,
        findings: found,
        regressions,
        nondeterminism: nondet,
        outcome: CiOutcome {
            exit: 0,
            fail_on,
            failed_by: Vec::new(),
            // Milestone 533 (tentative number): the flag, else hydo/ci.yaml, else false
            fail_on_failing_disk: failing_disk_flag || cfg.fail_on_failing_disk == Some(true),
            failing_disk: Vec::new(),
        },
        artifacts: CiArtifacts {
            exploration: Some("explore/exploration.json".into()),
            base_exploration: base_explore,
            report: "report.md".into(),
            junit: "junit.xml".into(),
        },
        stale_accepted: stale,
        history: hist.as_ref().map(|h| h.summary()),
        ..CiRun::default()
    };
    r.summary.wall_s = (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    decide(&mut r);
    let md = report::markdown(&r, &sets);
    let w = |n: &str, t: &str| {
        std::fs::write(out.join(n), t).unwrap_or_else(|e| die(&format!("{n}: {e}")))
    };
    w("report.md", &md);
    w("comment.md", &super::comment::markdown(&r));
    w("junit.xml", &report::junit(&r));
    hydo_results::write_document(&out.join("ci-run.json"), &r)
        .unwrap_or_else(|e| die(&format!("ci-run.json: {e}")));
    println!("\n{md}");
    println!(
        "hydo ci: wrote {}, report.md, comment.md and junit.xml (exit status {})",
        out.join("ci-run.json").display(),
        r.outcome.exit
    );
    r.outcome.exit as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(name: &str) -> Exploration {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../schema/examples/results/v1")
            .join(name)
            .join("exploration.json");
        match hydo_results::reader::document(&std::fs::read_to_string(p).unwrap()).unwrap() {
            hydo_results::reader::Record::Exploration(d) => *d,
            _ => panic!("not an exploration"),
        }
    }

    /// Two fault classes that end in the same check's verdict are one finding with two routes
    /// (docs/design/ci.md section 4.2): the key comes from the property id, the classes and the
    /// minimal schedules are its attributes.
    #[test]
    fn an_explorations_failures_group_by_finding_key() {
        let (f, nondet, classes) = findings_of(&example("mac-redis-exploration"));
        assert!(nondet.is_empty());
        assert_eq!(f.len(), 1, "{f:#?}");
        let x = &f[0];
        assert_eq!(
            x.key,
            key::key("invariant", "VIOLATION [redis.acked_writes_survive]")
        );
        assert_eq!(
            x.title,
            "VIOLATION [redis.acked_writes_survive] key k:# lost"
        );
        assert_eq!(x.classes, ["lying-disk", "unsafe-knob"]);
        assert_eq!(
            x.schedules,
            [
                "disk=lying:3 dseed=eac0b527c5ac67d9 | run C=20",
                "disk=cut dseed=1f16055b6d41c6d9 | run C=9 R=no"
            ]
        );
        assert_eq!(x.minimal, x.schedules[0]);
        assert_eq!(classes[&x.schedules[1]], "unsafe-knob");
    }

    /// The policy decides the exit status: new findings and failed regressions fail by default,
    /// findings already on the base do not.
    #[test]
    fn the_outcome_follows_fail_on() {
        let f = |state: &str| CiFinding {
            key: format!("f1:invariant:{state}"),
            title: state.into(),
            state: state.into(),
            ..CiFinding::default()
        };
        let mut r = CiRun {
            findings: vec![f("present"), f("pre-existing"), f("fixed"), f("changed")],
            outcome: CiOutcome {
                fail_on: vec!["new".into(), "reappeared".into(), "regression".into()],
                ..CiOutcome::default()
            },
            ..CiRun::default()
        };
        decide(&mut r);
        assert_eq!((r.outcome.exit, r.summary.findings), (0, 3));
        assert_eq!(r.summary.states["fixed"], 1);
        r.regressions.push(hydo_results::CiRegression {
            name: "lost-write".into(),
            as_expected: false,
            ..Default::default()
        });
        decide(&mut r);
        assert_eq!(r.outcome.exit, 1);
        assert_eq!(
            r.outcome.failed_by,
            ["regression lost-write not as expected"]
        );
        r.regressions.clear();
        r.findings.push(f("new"));
        decide(&mut r);
        assert_eq!(r.outcome.failed_by, ["new finding new"]);
        r.outcome.fail_on.push("present".into());
        decide(&mut r);
        assert_eq!(r.outcome.failed_by.len(), 2);
    }

    /// Milestone 533 (tentative number): a new finding seen only with a failing disk does not
    /// fail the run unless the run is told to fail on such findings; a finding seen also with a
    /// working disk fails it as before.
    #[test]
    fn a_finding_of_a_failing_disk_fails_only_when_asked() {
        let f = |key: &str, classes: &[&str]| CiFinding {
            key: format!("f1:invariant:{key}"),
            title: key.into(),
            state: "new".into(),
            classes: classes.iter().map(|c| c.to_string()).collect(),
            ..CiFinding::default()
        };
        let mut r = CiRun {
            findings: vec![
                f("ioerr", &["io-errors"]),
                f("lying", &["lying-disk", "corrupted-files"]),
            ],
            outcome: CiOutcome {
                fail_on: vec!["new".into(), "reappeared".into(), "regression".into()],
                ..CiOutcome::default()
            },
            ..CiRun::default()
        };
        decide(&mut r);
        assert_eq!(r.outcome.exit, 0);
        assert!(r.outcome.failed_by.is_empty());
        assert_eq!(
            r.outcome.failing_disk,
            ["new finding ioerr", "new finding lying"]
        );
        // a finding also seen with a working disk fails
        r.findings
            .push(f("both", &["io-errors", "durable-defaults"]));
        // a finding without classes (an error kind of runs without a class) fails
        r.findings.push(f("none", &[]));
        decide(&mut r);
        assert_eq!(r.outcome.exit, 1);
        assert_eq!(
            r.outcome.failed_by,
            ["new finding both", "new finding none"]
        );
        r.findings.truncate(2);
        r.outcome.fail_on_failing_disk = true;
        decide(&mut r);
        assert_eq!(r.outcome.exit, 1);
        assert_eq!(r.outcome.failed_by.len(), 2);
        assert!(r.outcome.failing_disk.is_empty());
        // the switch is in ci-run.json only when it is on
        let j = serde_json::to_string(&r.outcome).unwrap();
        assert!(j.contains("\"fail_on_failing_disk\":true"), "{j}");
        r.outcome.fail_on_failing_disk = false;
        decide(&mut r);
        let j = serde_json::to_string(&r.outcome).unwrap();
        assert!(!j.contains("fail_on_failing_disk"), "{j}");
        assert!(j.contains("\"failing_disk\":[\"new finding ioerr\""), "{j}");
    }

    /// Milestone 533 (tentative number): an error kind's finding takes the classes of the first
    /// runs in which the kind was new; a run without a class leaves them unknown.
    #[test]
    fn an_error_kind_takes_the_classes_of_its_runs() {
        let kind = |sig: &str| hydo_results::ErrorKind {
            signature: sig.into(),
            service: "app".into(),
            template: sig.into(),
            new: true,
            ..Default::default()
        };
        let doc = Exploration {
            error_kinds: Some(hydo_results::ErrorKinds {
                kinds: vec![kind("disk only"), kind("both"), kind("unknown")],
                ..Default::default()
            }),
            ..Default::default()
        };
        let (mut found, ..) = findings_of(&doc);
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|f| f.classes.is_empty()));
        let run = |class: Option<&str>, sigs: &[&str]| {
            let mut r = hydo_results::Run::new(
                "disk=ioerr:1 | run",
                hydo_results::Verdict {
                    kind: "ok".into(),
                    text: "HYDO-ORACLE: OK".into(),
                    ..Default::default()
                },
                "0123456789abcdef",
            );
            r.role = Some(hydo_results::role::FIRST.into());
            r.class = class.map(str::to_string);
            r.findings = sigs
                .iter()
                .map(|s| hydo_results::Finding {
                    kind: hydo_results::kind::ERROR_LOG.into(),
                    id: s.to_string(),
                    status: hydo_results::status::NEW.into(),
                    ..Default::default()
                })
                .collect();
            hydo_results::reader::Record::Run(Box::new(r))
        };
        let ev = hydo_results::Stream {
            records: vec![
                run(Some("io-errors"), &["disk only", "both"]),
                run(Some("durable-defaults"), &["both"]),
                run(None, &["unknown"]),
            ],
            ..Default::default()
        };
        error_kind_classes(&mut found, &doc, Some(&ev));
        let classes = |t: &str| {
            found
                .iter()
                .find(|f| f.title.ends_with(t))
                .unwrap()
                .classes
                .clone()
        };
        assert_eq!(classes("disk only"), ["io-errors"]);
        assert_eq!(classes("both"), ["durable-defaults", "io-errors"]);
        assert!(classes("unknown").is_empty());
    }

    /// A budget from history: the first seeds of the range that fit, by the measured seconds per
    /// seed of the recorded runs of the same engine, strategy and options.
    #[test]
    fn a_budget_becomes_a_seed_count_from_history() {
        let d = std::env::temp_dir().join(format!("hydo-ci-measured-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let rec = |id: &str, strategy: &str, seeds: &str, explore: f64, base: Option<f64>| {
            let r = CiRun {
                id: id.into(),
                commit: Some("c".into()),
                project: CiProject {
                    name: "redis".into(),
                    ..Default::default()
                },
                engine: hydo_results::Engine {
                    backend: Some("hvm".into()),
                    ..Default::default()
                },
                budget: CiBudget {
                    seeds: seeds.into(),
                    strategy: strategy.into(),
                    explore_s: Some(explore),
                    base_explore_s: base,
                    ..Default::default()
                },
                ..CiRun::default()
            };
            history::record(&d, &r, "main", None).unwrap();
        };
        // nothing measured yet: the range with the time limit
        assert!(history::measured(&d, "redis", "hvm", "swarm", &[], 10)
            .unwrap()
            .is_none());
        let c = choose_seeds(100.0, "1-50", false, None, false);
        assert_eq!((c.seeds, c.from.as_deref()), (None, Some("range")));
        rec("local:1", "swarm", "1-10", 40.0, Some(60.0));
        rec("local:2", "swarm", "1-10", 20.0, None);
        rec("local:3", "process", "1-10", 500.0, None);
        let m = history::measured(&d, "redis", "hvm", "swarm", &[], 10)
            .unwrap()
            .unwrap();
        assert_eq!(m.runs, 2);
        assert!((m.head_per_seed - 3.0).abs() < 1e-9);
        assert_eq!(m.base_per_seed, Some(6.0));
        // 100 s at 3 s per seed: 33 seeds; with the base explored too, 3 + 6 s: 11
        let c = choose_seeds(100.0, "1-50", false, Some(&m), false);
        assert_eq!(c.seeds.as_deref(), Some("1-33"));
        assert_eq!(c.from.as_deref(), Some("history"));
        assert_eq!(c.per_seed, Some(3.0));
        assert_eq!(
            choose_seeds(100.0, "5-50", true, Some(&m), false)
                .seeds
                .as_deref(),
            Some("5-15")
        );
        // never past the range, never below one seed, and a shard keeps its part
        assert_eq!(
            choose_seeds(1e6, "1-20", false, Some(&m), false)
                .seeds
                .as_deref(),
            Some("1-20")
        );
        assert_eq!(
            choose_seeds(0.5, "1-20", false, Some(&m), false)
                .seeds
                .as_deref(),
            Some("1-1")
        );
        assert_eq!(
            choose_seeds(100.0, "1-20", false, Some(&m), true).seeds,
            None
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
