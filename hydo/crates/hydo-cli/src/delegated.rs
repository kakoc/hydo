//! The commands that kept their place here after their ports: `hydo compose` (hydo-compose),
//! `hydo errors` (hydo-errors), `hydo guide | skill | init` (hydo-agents), `hydo explore` (the
//! hydo-explore crate, M102) and `hydo report`. (`hydo build` is Rust since M103: src/build.rs.)
//!
//! Each `cmd_*` here is the seam its port replaces: the argument handling, defaults and the
//! lines printed around the Python call are already the Rust CLI's, so a port swaps only the call.

use crate::ctx::{abspath, die, pjoin, Ctx, Platform, OUT};
use crate::hvxenv;
use crate::runs::{find_image, mac_kernel_for};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// hydo_errors.DEFAULT_FILES / default_file(): the project's reviewed list of expected error kinds.
pub fn known_errors_default() -> Option<String> {
    ["hydo/known-errors.yaml", "known-errors.yaml"]
        .into_iter()
        .find(|f| Path::new(f).is_file())
        .map(str::to_string)
}

// ---------------------------------------------------------------- explore (hydo-explore)

/// `hydo explore`: the explorer (the hydo-explore crate) in this process. Without `--workers` the
/// pool is sized from the machine and the image (hydo-explore), no longer a fixed 2 (Linux) or 4
/// (Mac).
///
/// In a terminal it ends with the problems counted in words and the command that shows them
/// (Milestone 230). When stdout is not a terminal, or with `--json`, it ends as before: the
/// explorer's summary as one JSON line and the report's path, which scripts and tests read.
/// The file of an exploration's folder that names the pid of each engine program while it runs
/// (Milestone 367; [`hydo_engine::children`]).
pub const ENGINES_LIST: &str = "engines.txt";

/// `hydo explore --contrast`'s time budget for the contrasts, when it was given (Milestone 570,
/// tentative number).
static CONTRAST: OnceLock<Option<u64>> = OnceLock::new();

pub fn cmd_explore(ctx: &Ctx, argv: &[String]) -> i32 {
    use std::io::IsTerminal;
    // Milestone 299: one exploration per combination of the manifest's configs: (src/configs.rs)
    if argv.iter().any(|a| a == "--configs") {
        return crate::configs::cmd(ctx, argv);
    }
    // Milestone 506: a stop of the explorer after its first schedule, and a wrong option, exit
    // with status 2, as every command that judges a system does when it could not finish; status
    // 1 means only that the system broke a property (`hydo guide workflow`, "Exit statuses"), and
    // since Milestone 520 that `--fail-on` found a problem. HYDO_STOP_STATUS=1 makes a stop 1.
    if !hydo_explore::NO_REFUSAL.load(std::sync::atomic::Ordering::Relaxed) {
        let stop = crate::ctx::stop_status();
        crate::ctx::DIE_CODE.store(stop, std::sync::atomic::Ordering::Relaxed);
        hydo_explore::DIE_CODE.store(stop, std::sync::atomic::Ordering::Relaxed);
    }
    let json = argv.iter().any(|a| a == "--json");
    // Milestone 365: record the exploration's findings in the findings store at its end
    let record = argv.iter().any(|a| a == "--record-findings");
    let mut args: Vec<String> = argv
        .iter()
        .filter(|a| *a != "--json" && *a != "--record-findings")
        .cloned()
        .collect();
    // Milestone 520: `--fail-on new[,reappeared,present]` exits with status 1 when the
    // exploration found a problem in one of these states against the project's known findings
    let fail_on = match take_fail_on(&mut args) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("hydo explore: {e}");
            return 2;
        }
    };
    // a `--schedule` exploration is one run without a list of failures: `hydo run` judges it
    if fail_on.is_some() && args.iter().any(|a| a == "--schedule") {
        eprintln!(
            "hydo explore: --fail-on judges the problems of an exploration of seeds, and \
             --schedule runs one schedule without them; `hydo run \"<schedule>\"` exits 1 for \
             its VIOLATION"
        );
        return 2;
    }
    // Milestone 570 (tentative number): `--contrast [--contrast-budget SECS]` runs each
    // problem's contrasts after the exploration
    let contrast = match crate::contrast::take_flags(&mut args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("hydo explore: {e}");
            return 2;
        }
    };
    if contrast.is_some() {
        let _ = CONTRAST.set(contrast);
    }
    let plain = !json && std::io::stdout().is_terminal();
    let mut rc = explore_with(ctx, &args, plain);
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| pjoin(OUT, "explore"));
    if let (Some(states), 0) = (&fail_on, rc) {
        // decided before the record below, which makes this exploration's findings known
        rc = judge_fail_on(ctx, Path::new(&out), states);
    }
    if record && rc != hydo_explore::REFUSED {
        // a program reads the summary line last on stdout: the record's line goes to stderr
        crate::findings::record_after(ctx, Path::new(&out), !plain);
    }
    rc
}

/// Take `--fail-on STATES` out of the explorer's options (Milestone 520): None without it.
/// Milestone 531 (tentative number): also `--fail-on-failing-disk`, which makes a finding seen
/// only with a failing disk fail too; it goes with `--fail-on`.
pub fn take_fail_on(args: &mut Vec<String>) -> Result<Option<crate::findings::FailOnArgs>, String> {
    let disk = args.iter().any(|a| a == "--fail-on-failing-disk");
    args.retain(|a| a != "--fail-on-failing-disk");
    let Some(i) = args.iter().position(|a| a == "--fail-on") else {
        if disk {
            return Err(format!(
                "--fail-on-failing-disk goes with --fail-on {}",
                crate::findings::FAIL_ON_STATES.join(",")
            ));
        }
        return Ok(None);
    };
    let Some(v) = args.get(i + 1).filter(|v| !v.starts_with("--")).cloned() else {
        return Err(format!(
            "--fail-on needs a state: {}",
            crate::findings::FAIL_ON_STATES.join(", ")
        ));
    };
    args.drain(i..i + 2);
    crate::findings::parse_fail_on(&v).map(|states| {
        Some(crate::findings::FailOnArgs {
            states,
            failing_disk: disk,
        })
    })
}

/// The status of an exploration in `out` that ran, by `--fail-on states` (Milestone 520): 1 when
/// it found a problem in one of the states, else 0, and the stop status when its findings could
/// not be read. Its lines go to stderr, so a program still reads the summary line last on stdout.
pub fn judge_fail_on(ctx: &Ctx, out: &Path, states: &crate::findings::FailOnArgs) -> i32 {
    let store = crate::findings::store_of(ctx, None);
    match crate::findings::fail_on(&store, out, states, None) {
        Ok(d) => {
            for l in crate::findings::fail_on_lines(&d, states, &store, out) {
                eprintln!("{l}");
            }
            i32::from(!d.failing.is_empty())
        }
        Err(e) => {
            eprintln!("hydo explore --fail-on: the findings were not read: {e}");
            crate::ctx::stop_status()
        }
    }
}

/// `hydo explore` with the end for a person (`plain`) or for a program (the summary line).
pub fn explore_with(ctx: &Ctx, argv: &[String], plain: bool) -> i32 {
    // `--merge DIR... --out DIR` (Milestone 304): the parts of one exploration, without an
    // image or a VM
    if argv.iter().any(|a| a == "--merge") {
        let rc = hydo_explore::merge::main_if_asked(argv, plain).unwrap_or(2);
        let i = argv.iter().position(|a| a == "--out");
        let out = i.and_then(|i| argv.get(i + 1)).cloned().unwrap_or_default();
        if rc == 0 && plain {
            if let Some(end) = crate::htmlreport::text::explore_end(Path::new(&out), &out) {
                print!("{end}");
                return rc;
            }
        }
        if rc == 0 {
            println!(
                "hydo: report: {}   (hydo report {out}; hydo report --html {out})",
                pjoin(&out, "report.md")
            );
        }
        return rc;
    }
    // Milestone 328: a stop before the explorer runs a schedule (no image, no engine, the
    // machine's memory) is a refusal, exit status 5 with a JSON line for a program; inside
    // `hydo ci run` ([`hydo_explore::NO_REFUSAL`]) the status stays that run's
    use std::sync::atomic::Ordering::Relaxed;
    let refusing = !hydo_explore::NO_REFUSAL.load(Relaxed);
    // the status of a stop after the first schedule: 2 for `hydo explore` (Milestone 506), 1
    // for each exploration of `hydo explore --configs`
    let after_start = crate::ctx::DIE_CODE.load(Relaxed);
    if refusing {
        crate::ctx::DIE_CODE.store(hydo_explore::REFUSED, Relaxed);
        crate::ctx::REFUSAL_JSON.store(!plain, Relaxed);
    }
    // `--no-diagnose`: no replay that reads the failing service's log of a problem whose runs
    // stopped with an error (Milestone 247; as `hydo run --no-diagnose`)
    let diagnose = !argv.iter().any(|a| a == "--no-diagnose");
    let mut args: Vec<String> = argv
        .iter()
        .filter(|a| *a != "--no-diagnose")
        .cloned()
        .collect();
    // `--live-routes DIR` (Milestone 397): the routes of the sources in DIR name the entry
    // points of the live page's flow; the explorer reads them from a file
    if let Some(i) = args.iter().position(|a| a == "--live-routes") {
        let dir = args
            .get(i + 1)
            .cloned()
            .unwrap_or_else(|| die("hydo explore: --live-routes takes the sources' folder"));
        let f = std::env::temp_dir().join(format!("hydo-live-routes-{}.json", std::process::id()));
        if let Err(e) = std::fs::write(&f, live_routes(&dir).to_string()) {
            die(&format!("hydo explore: {}: {e}", f.display()));
        }
        args.splice(
            i..i + 2,
            ["--live-entries".to_string(), f.display().to_string()],
        );
    }
    let linux = ctx.platform == Platform::Linux;
    let image = find_image(ctx, &mut args);
    if !args.iter().any(|a| a == "--out") {
        args.push("--out".into());
        args.push(pjoin(OUT, "explore"));
    }
    // Milestone 345: an aimed exploration's default seeds are its whole grid (the explorer's)
    if !args.iter().any(|a| {
        a == "--seeds" || a == "--schedule" || a == "--sweep" || a.starts_with("--reactive-at")
    }) {
        args.push("--seeds".into());
        args.push("1-20".into());
    }
    if !args.iter().any(|a| a == "--known-errors") {
        if let Some(kf) = known_errors_default() {
            args.push("--known-errors".into());
            args.push(abspath(Path::new(&kf)).display().to_string());
        }
    }
    let mut full: Vec<String> = Vec::new();
    prepare_engine(ctx);
    if linux && ctx.kvm {
        full.push("--backend".into());
        full.push("kvm".into());
    } else if !linux {
        // the scripted engine of the tests boots no kernel (its stand-in image has none)
        let kernel = match &ctx.config.pool.scripted_engine {
            Some(_) => std::path::PathBuf::from("scripted-kernel"),
            None => mac_kernel_for(ctx, &image, true),
        };
        full.push("--backend".into());
        full.push("hvm".into());
        full.push("--hvm-kernel".into());
        full.push(kernel.display().to_string());
    }
    full.push("--image".into());
    full.push(image.display().to_string());
    full.extend(args.iter().cloned());
    let env = explore_env(ctx, plain);
    // Milestone 367: a stop by SIGINT or SIGTERM stops the engines too, and their pids are in
    // the folder's engines.txt while they run (hydo guide workflow)
    hydo_engine::children::stop_on_signals();
    if let Some(i) = args.iter().position(|a| a == "--out") {
        if let Some(o) = args.get(i + 1) {
            hydo_engine::children::set_list(Some(Path::new(o).join(ENGINES_LIST)));
        }
    }
    // Milestone 453 (tentative number): `--first-run S --first-out DIR` (hydo onboard --auto's
    // run without faults on the exploration's first worker): its folder as `hydo run` makes it
    let first = flag_value(&args, "--first-run").zip(flag_value(&args, "--first-out"));
    // Milestone 456 (tentative number): `--first-fit FILE` (`--first-fit-again FILE` at the
    // second measure) decides Milestone 452's fit of guest RAM after a passing first run
    let fit = take_first_fit(&mut full);
    if let Some((s, _)) = &first {
        let _ = FIRST_RUN.set(FirstRun {
            image: image.clone(),
            sched: hydo_schedule::Schedule::canonical(s).unwrap_or_else(|| s.clone()),
            eargs: crate::runs::RunOpts::take(ctx, &mut Vec::new()).eargs(&image),
            backend: ctx.backend_name(),
            fit,
        });
    }
    let rc = hydo_explore::main_with(&full, &env);
    hydo_engine::children::set_list(None);
    if let (Some((_, dir)), hydo_explore::FIRST_RUN_STOPPED) = (&first, rc) {
        // Milestone 472 (tentative number): when `hydo onboard --auto` will raise guest RAM
        // after this failure (a SPIN or an exit budget used up at the import's guess, Milestones
        // 452 and 472), the diagnosis reads
        // only what the run kept: its replay boots the guest once more, to the SPIN, for an
        // answer that --auto does not use (a replay of a failed boot of Twenty took 645 s and
        // 908 s on KVM)
        let raise = FIRST_RUN
            .get()
            .and_then(|f| f.fit.as_ref())
            .is_some_and(|(manifest, _)| raise_ram_first(manifest, Path::new(dir)));
        crate::runs::diagnose_run(ctx, Path::new(dir), diagnose && !raise);
    }
    if refusing {
        crate::ctx::DIE_CODE.store(after_start, Relaxed);
    }
    let i = args.iter().position(|a| a == "--out").unwrap_or(0);
    let out = args.get(i + 1).cloned().unwrap_or_default();
    let report = pjoin(&out, "report.md");
    // Milestone 487 (tentative number): a guest far above what the runs used
    if rc == 0 {
        if let Some(l) =
            crate::ramfit::explore_note(Path::new(&out), crate::ramfit::mac_sharing(ctx))
        {
            println!("{l}");
        }
    }
    // the scripted engine of the tests runs no image
    if rc == 0 && diagnose && ctx.config.pool.scripted_engine.is_none() {
        for (tag, why) in explore_replays(ctx, Path::new(&out)) {
            eprintln!("hydo: the replay of {tag} did not read the failing service's log: {why}");
        }
        for line in walk_replays(ctx, Path::new(&out)) {
            eprintln!("hydo: {line}");
        }
    }
    if let (0, Some(Some(budget))) = (rc, CONTRAST.get()) {
        if ctx.config.pool.scripted_engine.is_none() {
            crate::contrast::for_exploration(ctx, Path::new(&out), *budget);
        }
    }
    if rc == 0 && plain {
        if let Some(end) = crate::htmlreport::text::explore_end(Path::new(&out), &out) {
            print!("{end}");
            return rc;
        }
    }
    if rc == 0 && Path::new(&report).exists() {
        println!(
            "hydo: report: {report}   (hydo report {out}; hydo repro {out} re-runs every failure)"
        );
    }
    rc
}

/// The engine's programs and tools for an exploration in this process: on Linux the bundled
/// tools on PATH, and with hvx the module and the engine program checked.
fn prepare_engine(ctx: &Ctx) {
    let linux = ctx.platform == Platform::Linux;
    if linux && ctx.kvm {
        // the KVM engine runs in this process; the bundled debugfs reads the image's manifest
        if let Some((_, path)) = hvxenv::tool_env(ctx).into_iter().find(|(k, _)| k == "PATH") {
            std::env::set_var("PATH", path);
        }
    } else if linux {
        ctx.require_hvx();
        let engine = hvxenv::engine(ctx);
        let probe = hydo_engine::hvx::Hvx {
            engine: engine.clone(),
            hvx_run: None,
            extra_env: Vec::new(),
            env: hvxenv::tool_env(ctx),
            config: ctx.config.env.clone(),
        };
        if let Some(p) = probe.missing_program() {
            die(&format!(
                "{} is not there (reinstall the release, or build it: cargo build --release -p hydo-hvx)",
                p.display()
            ));
        }
        // the bundled tools on PATH (the engine wrapper and the tools the explorer starts
        // inherit it); the release's paths, lock and engine reach the explorer in its
        // configuration (M144: no hydo variable is set in this process's environment)
        if let Some((_, path)) = hvxenv::tool_env(ctx).into_iter().find(|(k, _)| k == "PATH") {
            std::env::set_var("PATH", path);
        }
    }
}

/// The explorer's environment for `hydo explore` and `hydo shrink` (`plain`: a person reads the
/// end, Milestone 230).
fn explore_env(ctx: &Ctx, plain: bool) -> hydo_explore::Env {
    hydo_explore::Env {
        root: ctx.root.clone(),
        cli: true,
        plain_end: plain,
        config: if ctx.platform == Platform::Linux {
            hvxenv::explore_config(ctx)
        } else {
            ctx.config.clone()
        },
        // Milestone 328: a refusal for memory names the sessions that hold guests
        memory_hint: crate::inspect::session::memory_hint(&crate::inspect::session::running(ctx)),
        // Milestone 387: in a terminal, the problems as soon as the first report is written
        first_report: plain.then_some(print_first_report as fn(&Path)),
        first_run_done: Some(first_run_done),
    }
}

/// What `hydo explore --first-run` needs for its run's `result.json` (Milestone 453, tentative
/// number): the image, the schedule, and the engine arguments and engine that `hydo run`
/// records.
struct FirstRun {
    image: PathBuf,
    sched: String,
    eargs: Vec<String>,
    backend: &'static str,
    /// `--first-fit FILE`: the manifest whose `guest.ram_mib` the run's measure may raise, and
    /// whether it is the first measure (Milestone 456, tentative number)
    fit: Option<(PathBuf, bool)>,
}

/// Whether `hydo onboard --auto` raises `guest.ram_mib` of `manifest` after the failed first run
/// in `dir` ([`crate::autogen::ram_first`]).
fn raise_ram_first(manifest: &Path, dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return false;
    };
    let Ok(hydo_results::Results::Run { run, .. }) = hydo_results::read_dir(dir) else {
        return false;
    };
    crate::autogen::ram_first(&text, &run.verdict.text)
}

/// Take `--first-fit FILE` or `--first-fit-again FILE` out of the explorer's arguments
/// (Milestone 456, tentative number): (FILE, whether it is the first measure). `hydo onboard
/// --auto` gives it to step 4's `hydo explore --first-run`.
fn take_first_fit(args: &mut Vec<String>) -> Option<(PathBuf, bool)> {
    let mut fit = None;
    for (flag, first) in [("--first-fit", true), ("--first-fit-again", false)] {
        if let Some(i) = args.iter().position(|a| a == flag) {
            let f = args.get(i + 1).cloned().unwrap_or_else(|| {
                die(&format!(
                    "hydo explore: {flag} takes the manifest (hydo/hydo.yaml)"
                ))
            });
            args.drain(i..i + 2);
            fit = Some((PathBuf::from(f), first));
        }
    }
    fit
}

static FIRST_RUN: OnceLock<FirstRun> = OnceLock::new();

/// The value of `flag` in `args`.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).cloned()
}

/// The explorer's call after the run of `--first-run` (Milestone 453, tentative number): its
/// folder `dir` gets `result.json` as from `hydo run`, and the exploration goes on when the run
/// passed. A worker that did not boot ran nothing, so the folder gets no `result.json` (`hydo
/// onboard --auto` then runs `hydo run` for the boot's diagnosis).
fn first_run_done(dir: &Path, r: &hydo_explore::pool::Res) -> bool {
    let Some(c) = FIRST_RUN.get() else {
        return false;
    };
    let line = r
        .get("line")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    println!("{line}");
    let Some(run) =
        crate::runs::record_worker_run(&c.image, &c.sched, dir, &c.eargs, c.backend, line)
    else {
        return false;
    };
    println!(
        "hydo: run directory {}   (hydo repro {}  runs it again and compares fp=)",
        dir.display(),
        dir.display()
    );
    if run.verdict.kind != "ok" {
        return false;
    }
    // Milestone 456 (tentative number): Milestone 452's fit of guest RAM, before the first
    // schedule. Its faults restart the services, which then need the room that the run measured;
    // `hydo onboard --auto` decides the same fit from the same files, raises guest.ram_mib,
    // builds again and runs again
    if let Some((what, file)) = c.fit.as_ref().and_then(|(f, first)| {
        let text = std::fs::read_to_string(f).ok()?;
        let res = std::fs::read(dir.join("resources.json")).ok()?;
        let res: serde_json::Value = serde_json::from_slice(&res).ok()?;
        crate::autogen::fit_services_ram(&text, &res, *first).map(|(_, what)| (what, f))
    }) {
        println!(
            "hydo explore: the run without faults passed, but {what} ({} is not changed here): the exploration stops before its first schedule",
            file.display()
        );
        return false;
    }
    // Milestone 487 (tentative number): at the first measure, a guest far above what it used
    // goes down before the first schedule (hydo onboard --auto decides the same)
    if let Some((what, file)) = c
        .fit
        .as_ref()
        .filter(|(_, first)| *first)
        .and_then(|(f, _)| {
            let text = std::fs::read_to_string(f).ok()?;
            crate::autogen::lower_ram_after(&text, dir).map(|(_, what)| (what, f))
        })
    {
        println!(
            "hydo explore: the run without faults passed, but {what} ({} is not changed here): the exploration stops before its first schedule",
            file.display()
        );
        return false;
    }
    true
}

/// The first report in a terminal (Milestone 387): the problems found so far, before the
/// shrinks end. Nothing when no run failed.
fn print_first_report(dir: &Path) {
    let shown = dir.display().to_string();
    let Ok(hydo_results::Results::Exploration {
        doc: Some(doc),
        events,
        ..
    }) = hydo_results::read_dir(dir)
    else {
        return;
    };
    if doc.summary.failures == 0 {
        return;
    }
    let st = crate::htmlreport::exploration_story(dir, &doc, events.as_ref(), &shown);
    let open = st.items.iter().filter(|i| i.not_shrunk_yet).count();
    let n = st.failure_problems;
    let mut o = format!(
        "hydo: the first report: {} of {} runs failed, in {n} way{}.",
        doc.summary.failures,
        doc.summary.schedules,
        if n == 1 { "" } else { "s" },
    );
    if open > 0 {
        o.push_str(&format!(
            " hydo shrinks {} now, and until then each one shows its failing run. If you stop \
             it, the report stays complete, and `hydo shrink {} --problem N` shrinks one later.",
            if open == 1 { "it" } else { "them" },
            crate::inspect::work::quote(&shown),
        ));
    }
    println!("{o}");
    println!(
        "See them now: hydo report {}",
        crate::inspect::work::quote(&shown)
    );
}

/// `hydo shrink <explore dir> --problem N | --all` (Milestone 387): shrink a problem that the
/// exploration reported before its shrink (`hydo explore --shrink-later`, or an exploration that
/// was stopped during its shrinks), with the explorer's shrinker and the exploration's engine
/// and options. The minimal schedule goes into the same folder's exploration.json, report.md
/// and events.jsonl. Since Milestone 405 the folder may be a merged exploration: its parts
/// explored with `--shrink-later` leave each problem of the merged list to shrink once.
/// `--list` prints the numbers of the problems that wait, and `--fold DIR...` puts the shrinks
/// made in copies of the folder into it.
pub fn cmd_shrink(ctx: &Ctx, argv: &[String]) -> i32 {
    const USAGE: &str =
        "usage: hydo shrink <explore dir> --problem N | --all | --list | --fold DIR...";
    let mut dir: Option<String> = None;
    let mut problem: Option<usize> = None;
    let mut kind: Option<String> = None;
    let mut all = false;
    let mut list = false;
    let mut fold: Option<Vec<std::path::PathBuf>> = None;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--problem" => match it.next() {
                // Milestone 405: one error kind of the services' error lines (`--list`)
                Some(v) if v.starts_with("kind-") && v.len() > 5 => {
                    kind = Some(v["kind-".len()..].to_string())
                }
                Some(v) => match v.parse() {
                    Ok(n) if n > 0 => problem = Some(n),
                    _ => die(&format!(
                        "--problem takes a number from 1, or kind-<signature>\n{USAGE}"
                    )),
                },
                None => die(&format!(
                    "--problem takes a number from 1, or kind-<signature>\n{USAGE}"
                )),
            },
            "--all" => all = true,
            "--list" => list = true,
            "--fold" => fold = Some(Vec::new()),
            d if fold.is_some() && dir.is_some() && !d.starts_with("--") => {
                fold.as_mut().expect("fold").push(d.into())
            }
            d if dir.is_none() && !d.starts_with("--") => dir = Some(d.to_string()),
            _ => die(USAGE),
        }
    }
    let Some(dir) = dir else { die(USAGE) };
    let modes = [
        problem.is_some() || kind.is_some(),
        all,
        list,
        fold.is_some(),
    ];
    if modes.iter().filter(|m| **m).count() != 1 {
        die(USAGE);
    }
    let p = Path::new(&dir);
    if let Some(from) = fold {
        if from.is_empty() {
            die(&format!("--fold names the folders of the shrinks\n{USAGE}"));
        }
        return match hydo_explore::run::shrinks::fold_main(p, &from) {
            Ok(o) => {
                for (seed, minimal, _) in o.shrunk {
                    println!("hydo: the failure of seed {seed}: {minimal}");
                }
                for (sig, minimal, _) in o.errors {
                    println!("hydo: the error lines of kind {sig}: {minimal}");
                }
                println!("See it: hydo report {}", crate::inspect::work::quote(&dir));
                0
            }
            Err(e) => die(&format!("hydo shrink --fold: {e}")),
        };
    }
    let (doc, events) = match hydo_results::read_dir(p) {
        Ok(hydo_results::Results::Exploration {
            doc: Some(doc),
            events,
            ..
        }) => (doc, events),
        _ => die(&format!(
            "{dir}: no exploration.json (an exploration writes it after its first runs)"
        )),
    };
    use hydo_explore::run::shrinks;
    let waiting = shrinks::unshrunk_groups(p).unwrap_or_else(|e| die(&e));
    let kinds_waiting = shrinks::unshrunk_errors(p).unwrap_or_else(|e| die(&e));
    let errors_waiting = !kinds_waiting.is_empty();
    if list {
        // the problems that wait for their shrink, by their numbers in `hydo report`; the
        // services' error lines are one problem, listed as one `kind-<signature>` per kind, so
        // that each kind can shrink on a machine of its own (Milestone 405)
        let st = crate::htmlreport::exploration_story(p, &doc, events.as_ref(), &dir);
        for (i, item) in st.items.iter().enumerate() {
            if item.link == "errors" {
                for k in &kinds_waiting {
                    println!("kind-{k}");
                }
            } else if waiting.iter().any(|x| item.seeds.contains(&x.1)) {
                println!("{}", i + 1);
            }
        }
        return 0;
    }
    let what: shrinks::ShrinkWhat = match problem {
        None if kind.is_some() => {
            let k = kind.clone().unwrap_or_default();
            if !kinds_waiting.contains(&k) {
                die(&format!(
                    "{dir}: no error kind {k} waits for its shrink (hydo shrink {dir} --list)"
                ));
            }
            shrinks::ShrinkWhat {
                seeds: Vec::new(),
                errors: true,
                kinds: vec![k],
            }
        }
        None => shrinks::ShrinkWhat {
            seeds: waiting.iter().map(|x| x.1).collect(),
            errors: errors_waiting,
            kinds: Vec::new(),
        },
        Some(n) => {
            let st = crate::htmlreport::exploration_story(p, &doc, events.as_ref(), &dir);
            let Some(item) = st.items.get(n - 1) else {
                die(&format!(
                    "{dir}: problem {n}: the exploration has {} problem{} (hydo report numbers them)",
                    st.items.len(),
                    if st.items.len() == 1 { "" } else { "s" }
                ))
            };
            // the services' error lines are one problem: every new kind that waits
            let errors = item.link == "errors" && errors_waiting;
            let s: Vec<i64> = waiting
                .iter()
                .map(|x| x.1)
                .filter(|sd| item.seeds.contains(sd))
                .collect();
            if s.is_empty() && !errors {
                die(&format!(
                    "{dir}: problem {n} waits for no shrink: it has its minimal schedule, or hydo \
                     does not shrink it (hydo report --details says which)"
                ));
            }
            shrinks::ShrinkWhat {
                seeds: s,
                errors,
                kinds: Vec::new(),
            }
        }
    };
    if what.seeds.is_empty() && !what.errors {
        println!("hydo: {dir}: no problem waits for its shrink");
        return 0;
    }
    prepare_engine(ctx);
    let env = explore_env(ctx, true);
    match hydo_explore::shrink_main(p, &what, &env) {
        Ok(o) => {
            for (seed, minimal, tries) in o.shrunk {
                println!(
                    "hydo: the failure of seed {seed} shrank to {minimal} ({tries} shrink runs)"
                );
            }
            for (sig, minimal, tries) in o.errors {
                println!(
                    "hydo: the error lines of kind {sig} shrank to {minimal} ({tries} shrink runs)"
                );
            }
            println!("See it: hydo report {}", crate::inspect::work::quote(&dir));
            0
        }
        Err(e) => die(&format!("hydo shrink: {e}")),
    }
}

/// The most problems of one exploration that [`explore_replays`] runs again.
const REPLAYS_MAX: usize = 4;

/// A minimal schedule's walk with recording on (Milestone 258): its `I=` value with `,rec`, or
/// None for a schedule without a walk (or one that records already). With the step of the
/// failure, the replay records that step, `,rec<step>` (Milestone 267); without it, the walker
/// records the last step that takes an action.
pub fn with_recording(sched: &str, step: Option<u64>) -> Option<String> {
    let (host, guest) = sched.split_once('|')?;
    let mut found = false;
    let words: Vec<String> = guest
        .split_whitespace()
        .map(|w| match w.strip_prefix("I=") {
            Some(v) if !v.split(',').any(|f| f.starts_with("rec")) => {
                found = true;
                match step {
                    Some(s) => format!("{w},rec{s}"),
                    None => format!("{w},rec"),
                }
            }
            _ => w.to_string(),
        })
        .collect();
    found.then(|| format!("{}| {}", host, words.join(" ")))
}

/// A schedule's walk without recording (Milestone 270): its `I=` value without `rec` or
/// `rec<step>`, or None for a schedule whose walk does not record. A recording replay repeats
/// the actions of this schedule's run.
pub fn without_recording(sched: &str) -> Option<String> {
    let (host, guest) = sched.split_once('|')?;
    let mut found = false;
    let words: Vec<String> = guest
        .split_whitespace()
        .map(|w| match w.strip_prefix("I=") {
            Some(v) if v.split(',').any(|f| f.starts_with("rec")) => {
                found = true;
                let kept: Vec<&str> = v.split(',').filter(|f| !f.starts_with("rec")).collect();
                format!("I={}", kept.join(","))
            }
            _ => w.to_string(),
        })
        .collect();
    found.then(|| format!("{}| {}", host, words.join(" ")))
}

/// What a recording replay's line adds when the replay could not repeat every action of the run
/// it replays (Milestone 270): each action that it left out, with the walker's reason.
pub fn left_out_note(console: &str) -> String {
    let left = hydo_manifest::browser::walk_left_out(console);
    if left.is_empty() {
        return String::new();
    }
    let n = left.len();
    let each: Vec<String> = left
        .iter()
        .take(3)
        .map(|(at, what)| format!("action {at}: {what}"))
        .collect();
    format!(
        "; it could not repeat {n} action{} of the failing run and left {} out ({}{})",
        if n == 1 { "" } else { "s" },
        if n == 1 { "it" } else { "them" },
        each.join("; "),
        if n > 3 { "; ..." } else { "" }
    )
}

/// The recording replays of an exploration's minimal schedules (Milestone 258): for each, the
/// index of its shrink in `doc.shrinks`, its schedule with recording on, and its folder under
/// `replays/` (`rec-<k>`). [`walk_replays`] runs them, and `hydo report` links each problem's
/// (Milestone 301).
pub fn recordings(doc: &hydo_results::Exploration) -> Vec<(usize, String, String)> {
    doc.shrinks
        .iter()
        .enumerate()
        .filter_map(|(i, s)| with_recording(&s.minimal, failing_step(&s.verdict)).map(|r| (i, r)))
        .take(REPLAYS_MAX)
        .enumerate()
        .map(|(k, (i, r))| (i, r, format!("rec-{}", k + 1)))
        .collect()
}

/// The step of a walk in which a verdict's first violation happened (Milestone 267): the walker
/// names the test of step `s` `walk step <s>`, and a page's finding says during which test it
/// happened.
pub fn failing_step(verdict: &str) -> Option<u64> {
    let at = verdict.find("walk step ")? + "walk step ".len();
    let digits: String = verdict[at..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// The last step of `hydo explore` for a walk through the pages (Milestone 258): each minimal
/// schedule with a walk (at most [`REPLAYS_MAX`]) runs once more with recording on (`I=...,rec`),
/// into `replays/rec-<k>/` of the exploration's folder. Its `screens/` gets a video and a
/// Playwright trace of the step that failed (Milestone 267; of the last step with an action when
/// the verdict names no step), and the walk as `repro.spec.ts`. Recording costs guest time, so
/// the replay is a run of its own with its own fingerprint: the line says whether it ended with
/// the minimal schedule's verdict. The exploration's own files do not change.
pub fn walk_replays(ctx: &Ctx, dir: &Path) -> Vec<String> {
    let Ok(hydo_results::Results::Exploration { doc: Some(doc), .. }) = hydo_results::read_dir(dir)
    else {
        return Vec::new();
    };
    let image = Path::new(&doc.image.path);
    let mut opts = crate::runs::RunOpts::of_eargs(doc.engine.args.as_deref().unwrap_or(&[]));
    if opts.vcpus.is_none() {
        opts.vcpus = doc.engine.vcpus.filter(|n| *n > 1).map(|n| n as u32);
    }
    let recs = recordings(&doc);
    let k = replays_at_once(ctx, &doc, recs.len());
    side_by_side(recs, k, |(i, rec, folder)| {
        let s = &doc.shrinks[i];
        let out = dir.join(crate::htmlreport::REPLAYS).join(folder);
        let _ = std::fs::create_dir_all(&out);
        let shown = out.display();
        // Milestone 270: the recording repeats the actions of the minimal schedule's confirmation
        // run, which is the run of the same schedule without rec
        let script = s.confirmations.iter().find_map(|c| {
            let tag = c.tag.as_deref()?;
            let console =
                crate::ctx::read_text(&dir.join("consoles").join(format!("{tag}.log"))).ok()?;
            hydo_manifest::browser::walk_script(&console)
        });
        let ran = crate::runs::try_run_to_dir_scripted(
            ctx,
            image,
            doc.image.sha256.clone(),
            &rec,
            &out,
            &opts,
            script,
        );
        match ran {
            Err(w) => format!("the recording of {} did not run: {w}", s.minimal),
            Ok(None) => format!("the recording of {} gave no result ({shown})", s.minimal),
            Ok(Some(run)) => {
                let same = run.verdict.text == s.verdict
                    || hydo_explore::results::signature(&run.verdict.text)
                        == hydo_explore::results::signature(&s.verdict);
                let console = crate::ctx::read_text(&out.join("one.log")).unwrap_or_default();
                if same {
                    format!(
                        "the walk of {} ended with the same verdict with recording on: video, trace and repro.spec.ts in {shown}/screens{}",
                        s.minimal,
                        left_out_note(&console)
                    )
                } else {
                    // Milestone 301: say plainly that the video is not of the failure
                    format!(
                        "the walk of {} did not fail with recording on, so its video in {shown}/screens shows no failure: it ended {} (recording slows the browser, and a failure that depends on the walk's timing can pass in the recorded run; the minimal schedule without recording still fails){}",
                        s.minimal,
                        run.verdict.text.trim_start_matches("HYDO-ORACLE: "),
                        left_out_note(&console)
                    )
                }
            }
        }
    })
}

/// The last step of `hydo explore` (Milestone 247): a service's own log is in no file of an
/// exploration, so for each problem whose run stopped with an error (at most [`REPLAYS_MAX`]),
/// its schedule runs once more from a fresh boot, as `hydo run` runs it, into `replays/<tag>/` of
/// the exploration's folder, with `hydo run`'s diagnosis, whose replay reads the failing
/// service's log (`logs/<service>.log` there). `hydo report` quotes the log's last lines under the
/// problem when that run ended with the same failure. The exploration's own files do not change.
/// Returns the runs that gave no diagnosis, with the reason.
pub fn explore_replays(ctx: &Ctx, dir: &Path) -> Vec<(String, String)> {
    let Ok(hydo_results::Results::Exploration {
        doc: Some(doc),
        events,
        ..
    }) = hydo_results::read_dir(dir)
    else {
        return Vec::new();
    };
    let shown = dir.display().to_string();
    let replays: Vec<(String, String)> =
        crate::htmlreport::exploration_story(dir, &doc, events.as_ref(), &shown)
            .items
            .iter()
            .filter_map(|i| i.replay.clone())
            .take(REPLAYS_MAX)
            .filter_map(|tag| {
                let f = doc
                    .failures
                    .iter()
                    .find(|f| f.run.tag.as_deref() == Some(tag.as_str()))?;
                Some((tag, f.run.schedule.clone()))
            })
            .collect();
    let image = Path::new(&doc.image.path);
    let mut opts = crate::runs::RunOpts::of_eargs(doc.engine.args.as_deref().unwrap_or(&[]));
    if opts.vcpus.is_none() {
        opts.vcpus = doc.engine.vcpus.filter(|n| *n > 1).map(|n| n as u32);
    }
    let k = replays_at_once(ctx, &doc, replays.len());
    if replays.len() > 1 {
        eprintln!(
            "hydo explore: {} replays from fresh boots read the failing services' logs, {k} side by side",
            replays.len()
        );
    }
    let ended = side_by_side(replays, k, |(tag, sched)| {
        let out = dir.join(crate::htmlreport::REPLAYS).join(&tag);
        let _ = std::fs::create_dir_all(&out);
        let why = match crate::runs::try_run_to_dir(
            ctx,
            image,
            doc.image.sha256.clone(),
            &sched,
            &out,
            &opts,
        ) {
            Err(w) => Some(w),
            Ok(None) => Some(format!("no result (engine.log in {})", out.display())),
            Ok(Some(mut run)) if run.verdict.kind != "ok" => {
                match crate::inspect::diagnose::for_run(ctx, &out, true) {
                    Some(d) => {
                        run.diagnosis = Some(d);
                        hydo_results::write_document(&out.join(hydo_results::RUN_DOC), &run)
                            .err()
                            .map(|e| e.to_string())
                    }
                    None => Some("no diagnosis".into()),
                }
            }
            Ok(Some(run)) => Some(format!("it ended with {}", run.verdict.text)),
        };
        why.map(|w| (tag, w))
    });
    ended.into_iter().flatten().collect()
}

/// Milestone 504 (tentative number): how many of an exploration's `n` replays from fresh boots
/// run side by side. At most as many as the exploration had workers (what its pool found room
/// for, and `--workers`), as the machine has free hardware threads now, and as its memory holds
/// now beside a reserve ([`hydo_explore::pool::side_by_side`]). A run from a fresh boot holds the
/// guest RAM it touches: on hvx and the Mac all of it (on hvx the image too), on KVM what the
/// guest uses, at most all of it. Where this process's pool measured a worker's memory (KVM's
/// memory gate, Milestone 500), a replay counts twice that, as the gate counts a worker.
/// Each replay is a deterministic run into its own folder, so the order changes no result. The
/// Mac engine in this process (`HYDO_HVM=inproc`) runs one: a process has at most one VM there.
fn replays_at_once(ctx: &Ctx, doc: &hydo_results::Exploration, n: usize) -> usize {
    let one_vm = doc.engine.backend.as_deref() == Some("hvm")
        && ctx.config.hvm.choice == hydo_config::hvm::Choice::InProcess;
    if n < 2 || one_vm {
        return 1;
    }
    let ram = doc.engine.ram_mib.unwrap_or(1024);
    let img = std::fs::metadata(&doc.image.path).map_or(0, |m| m.len() >> 20);
    let fresh = match doc.engine.backend.as_deref() {
        Some("hvx") => ram + img + 256,
        _ => ram + 256,
    };
    let per_run = match (
        doc.engine.backend.as_deref(),
        hydo_explore::pool::measured_worker_mib(),
    ) {
        (Some("kvm"), Some(m)) => (2 * m).min(fresh),
        _ => fresh,
    };
    let workers = doc.engine.workers.unwrap_or(1).max(1) as usize;
    hydo_explore::pool::side_by_side(
        n.min(workers),
        hydo_explore::run::free_threads(),
        hydo_engine::available_mib(),
        per_run,
    )
}

/// `f` of each job, at most `k` at once, in threads of this process; the answers in the jobs'
/// order (Milestone 504, tentative number).
pub(crate) fn side_by_side<T: Send, R: Send>(
    jobs: Vec<T>,
    k: usize,
    f: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    if k <= 1 || jobs.len() <= 1 {
        return jobs.into_iter().map(f).collect();
    }
    let n = jobs.len();
    let queue = std::sync::Mutex::new(jobs.into_iter().enumerate().collect::<Vec<_>>().into_iter());
    let out: std::sync::Mutex<Vec<Option<R>>> =
        std::sync::Mutex::new((0..n).map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..k.min(n) {
            sc.spawn(|| loop {
                let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some((i, job)) = next else { break };
                let r = f(job);
                out.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(r);
            });
        }
    });
    out.into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .flatten()
        .collect()
}

// ---------------------------------------------------------------- report (Rust)

/// `hydo report [DIR]`: the report of an exploration (report.md, made from its exploration.json
/// by the results reader) or of a run (its result.json); while an exploration still runs, how
/// far its event stream has got.
/// For a run directory's report: what each check said the last time it held, read from the
/// run's consoles (Milestone 239: a passing run's report named no check's last line, so the
/// user had to open the run directory to see what a check judged). Empty when nothing held
/// with details.
fn held_lines(dir: &Path) -> String {
    let mut text = String::new();
    for f in ["one.log", "one.recovery.log"] {
        if let Ok(b) = std::fs::read(dir.join(f)) {
            text.push_str(&String::from_utf8_lossy(&b));
        }
    }
    let held = hydo_explore::results::last_held(&text);
    if held.is_empty() {
        return String::new();
    }
    let w = held.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    let mut o = String::from("\nwhat each check said the last time it held:\n");
    for (k, v) in held {
        o.push_str(&format!("  {k:<w$}  {v}\n"));
    }
    o
}

/// The error paths of a run or exploration directory (Milestone 306): an exploration's, or one
/// run's with the plan next to its image.
pub fn paths_of_dir(d: &Path) -> Result<hydo_results::PathCoverage, String> {
    let none = "it recorded no error paths: build the image with `error_paths: true` in a \
                `contracts:` entry of hydo.yaml (hydo guide error-paths)";
    match hydo_results::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))? {
        hydo_results::Results::Exploration { doc: Some(doc), .. } => doc
            .paths
            .ok_or_else(|| format!("{}: the exploration: {none}", d.display())),
        hydo_results::Results::Exploration { .. } => {
            Err(format!("{}: the exploration has not finished", d.display()))
        }
        hydo_results::Results::Run { run, .. } => {
            let rp = run
                .paths
                .clone()
                .ok_or_else(|| format!("{}: the run: {none}", d.display()))?;
            let img = run
                .image
                .as_ref()
                .map(|i| i.resolved.clone().unwrap_or_else(|| i.path.clone()))
                .ok_or_else(|| format!("{}: the run names no image", d.display()))?;
            let plan = match hydo_contracts::plan::plan_of_image(Path::new(&img)) {
                Some(Ok(p)) => p,
                Some(Err(e)) => return Err(e),
                None => return Err(format!("{img}: no plan next to the image")),
            };
            Ok(hydo_explore::paths::of_run(&plan, &run.schedule, rp))
        }
    }
}

/// `hydo report --paths [DIR] [--against DIR2]` (Milestone 306).
fn report_paths(argv: &[String]) -> i32 {
    let mut d = None;
    let mut against = None;
    let mut it = argv.iter().filter(|a| *a != "--paths");
    while let Some(a) = it.next() {
        if a == "--against" {
            against = it.next().cloned();
        } else if d.is_none() {
            d = Some(a.clone());
        }
    }
    let d = d.unwrap_or_else(|| pjoin(OUT, "explore"));
    let c = paths_of_dir(Path::new(&d)).unwrap_or_else(|e| die(&e));
    let other = against.map(|a| paths_of_dir(Path::new(&a)).unwrap_or_else(|e| die(&e)));
    let mut o = std::io::stdout().lock();
    for l in hydo_explore::paths::text(&c, other.as_ref()) {
        let _ = writeln!(o, "{l}");
    }
    0
}

/// `hydo report --live [DIR...] [--port N] [--against DIR2] [--showcase [--routes DIR]
/// [--notes FILE]]` (Milestone 394, docs/design/live-map.md): the live map of a finished
/// exploration, or of one run, served on 127.0.0.1 until the process is stopped. What DIR2's
/// runs reached (an exploration made with `--no-faults`) counts as reached without a fault.
/// Several DIRs of one image play one after another (Milestone 397's third follow-up), and the
/// notes name the known and documented failures and the runs left out.
fn report_live(argv: &[String]) -> i32 {
    let mut d = None;
    let mut more: Vec<std::path::PathBuf> = Vec::new();
    let mut against = None;
    let mut port = hydo_explore::live::PORT;
    let mut opts = hydo_explore::live::Opts::default();
    let mut it = argv.iter().filter(|a| *a != "--live");
    while let Some(a) = it.next() {
        if a == "--showcase" {
            // Milestone 397: the page for people new to hydo
            opts.showcase = true;
        } else if a == "--routes" {
            let dir = it
                .next()
                .unwrap_or_else(|| die("hydo report --live: --routes takes the sources' folder"));
            opts.entries = Some(live_routes(dir));
        } else if a == "--notes" {
            let f = it
                .next()
                .unwrap_or_else(|| die("hydo report --live: --notes takes the notes file"));
            opts.notes = hydo_explore::live::read_notes(Path::new(f))
                .unwrap_or_else(|e| die(&format!("hydo report --live: --notes {e}")));
        } else if a == "--against" {
            against = it.next().cloned();
        } else if a == "--port" {
            port = it.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
                die("hydo report --live: --port takes a TCP port (0: any free one)")
            });
        } else if d.is_none() {
            d = Some(a.clone());
        } else {
            more.push(std::path::PathBuf::from(a));
        }
    }
    let d = std::path::PathBuf::from(d.unwrap_or_else(|| pjoin(OUT, "explore")));
    for x in std::iter::once(&d).chain(&more) {
        if !x.is_dir() {
            die(&format!(
                "hydo report --live: {} is not a directory",
                x.display()
            ));
        }
    }
    opts.more = more;
    // a run directory has no map of its own, and an exploration whose map is gone: it is made
    // from the plan next to its image (for an exploration, the image of its stream's start
    // record, Milestone 397's follow-up)
    if !d.join(hydo_explore::funcs::MAP_FILE).is_file() {
        let start_image = std::fs::read_to_string(d.join(hydo_results::EVENTS))
            .ok()
            .and_then(|t| {
                let first = t.lines().next()?.to_string();
                let v: serde_json::Value = serde_json::from_str(&first).ok()?;
                v.pointer("/image/path")?.as_str().map(str::to_string)
            });
        if let Some(i) = start_image {
            if let Some(Ok(plan)) = hydo_contracts::plan::plan_of_image(Path::new(&i)) {
                let _ = hydo_explore::funcs::write_map(&plan, &d);
            }
        }
    }
    if !d.join(hydo_explore::funcs::MAP_FILE).is_file() {
        if let Ok(hydo_results::Results::Run { run, .. }) = hydo_results::read_dir(&d) {
            let img = run
                .image
                .as_ref()
                .map(|i| i.resolved.clone().unwrap_or_else(|| i.path.clone()));
            if let Some(Some(Ok(plan))) =
                img.map(|i| hydo_contracts::plan::plan_of_image(Path::new(&i)))
            {
                let _ = hydo_explore::funcs::write_map(&plan, &d);
            }
        }
    }
    if !d.join(hydo_explore::funcs::MAP_FILE).is_file() {
        eprintln!(
            "hydo report --live: {} has no map of the code: build the image with \
             `all_functions: true` in a `contracts:` entry of hydo.yaml (hydo guide error-paths); \
             the page shows the runs only",
            d.display()
        );
    }
    match hydo_explore::live::serve_forever_with(&d, port, against.as_deref().map(Path::new), opts)
    {
        Ok(()) => 0,
        Err(e) => die(&format!("hydo report --live: {e}")),
    }
}

/// The entry points of the live page's flow (Milestone 397): the routes that write of the
/// sources in `dir`, each with its handler's file and line, as `hydo rules scan --kind writes
/// --json` lists them. The page names a root of the flow by the route whose handler is that
/// function.
pub fn live_routes(dir: &str) -> serde_json::Value {
    let p = Path::new(dir);
    if !p.is_dir() {
        die(&format!(
            "--routes {dir}: not a folder (the sources of the program)"
        ));
    }
    let w = crate::writescan::scan_writes(p);
    let routes: Vec<serde_json::Value> = w
        .routes
        .iter()
        .chain(w.reads.iter())
        .enumerate()
        .map(|(i, r)| crate::writescan::route_json(r, i + 1))
        .collect();
    serde_json::json!({"dir": dir, "routes": routes})
}

pub fn cmd_report(_ctx: &Ctx, argv: &[String]) -> i32 {
    // `--live`: the live map of the code the runs reached (Milestone 394)
    if argv.iter().any(|a| a == "--live") {
        return report_live(argv);
    }
    // `--paths`: which error paths ran (Milestone 306)
    if argv.iter().any(|a| a == "--paths") {
        return report_paths(argv);
    }
    // `--video`: a guided video of one run of a walk (Milestone 399, src/video.rs)
    if argv.iter().any(|a| a == "--video") {
        return crate::video::cmd(_ctx, argv);
    }
    // `--html`: one web page instead (src/htmlreport.rs)
    if argv.iter().any(|a| a == "--html") {
        let rest: Vec<String> = argv.iter().filter(|a| *a != "--html").cloned().collect();
        return crate::htmlreport::cmd(&rest);
    }
    // `--details`: the technical report (report.md's text) instead of the problems in words
    let details = argv.iter().any(|a| a == "--details");
    // Milestone 345: several explorations of one image, their problems as one list
    let dirs: Vec<String> = argv
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    if dirs.len() > 1 {
        if details {
            die("hydo report --details takes one directory; give the explorations one by one");
        }
        let rounds = crate::htmlreport::merged::read(&dirs)
            .unwrap_or_else(|e| die(&format!("no report: {e}")));
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(crate::htmlreport::merged::text(&rounds).as_bytes());
        return 0;
    }
    let d = argv
        .iter()
        .find(|a| *a != "--details")
        .cloned()
        .unwrap_or_else(|| pjoin(OUT, "explore"));
    // `hydo compare-versions`' answer (Milestone 298): a directory of its own
    if let Some((_, doc)) = hydo_results::compare_of(Path::new(&d)) {
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(crate::compare::report_lines(&doc).as_bytes());
        return 0;
    }
    // `hydo explore --configs`' answer (Milestone 299): the table of its combinations
    if let Some(doc) = hydo_results::configs_of(Path::new(&d)) {
        print!("{}", crate::configs::text(&doc, &d));
        return 0;
    }
    // `hydo versions`' answer (M221): next to the report of the run or exploration it came from,
    // or alone for a directory with only versions.json
    let versions = hydo_results::versions_of(Path::new(&d));
    let r = match hydo_results::read_dir(Path::new(&d)) {
        Ok(r) => r,
        Err(e) => match &versions {
            Some((p, v)) if p.parent() == Some(Path::new(&d)) => {
                let mut o = std::io::stdout().lock();
                for f in &v.findings {
                    let _ = o.write_all(crate::versions::text(f).as_bytes());
                    let _ = o.write_all(b"\n");
                }
                return 0;
            }
            _ => die(&format!("no report: {e}")),
        },
    };
    let mut text = match r {
        hydo_results::Results::Run { run, .. } if details => {
            hydo_explore::md::run_report(&run) + &held_lines(Path::new(&d))
        }
        // the plain summary of the run's web page (Milestone 247)
        hydo_results::Results::Run { run, .. } => {
            crate::htmlreport::text::run(Path::new(&d), &run, &d)
        }
        hydo_results::Results::Exploration { doc: Some(doc), .. } if details => {
            hydo_explore::md::report(&doc)
        }
        hydo_results::Results::Exploration {
            doc: Some(doc),
            events,
            ..
        } => crate::htmlreport::text::exploration(Path::new(&d), &doc, events.as_ref(), &d),
        hydo_results::Results::Exploration {
            doc: None,
            events: Some(ev),
            ..
        } => {
            let first: Vec<_> = ev
                .runs()
                .filter(|r| r.role.as_deref() == Some(hydo_results::role::FIRST))
                .collect();
            format!(
                "hydo: {d}: the exploration has not finished: {} schedules run, {} failing so far\n",
                first.len(),
                first.iter().filter(|r| r.verdict.kind != "ok").count()
            )
        }
        hydo_results::Results::Exploration { .. } => die(&format!("no report in {d}")),
    };
    if let Some((p, v)) = &versions {
        let md = text.starts_with('#');
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&crate::versions::report_lines(v, p, md));
    }
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(text.as_bytes());
    0
}

// ---------------------------------------------------------------- errors (the hydo-errors crate)

pub fn cmd_errors(_ctx: &Ctx, argv: &[String]) -> i32 {
    hydo_errors::cli(argv, &pjoin(OUT, "explore"))
}

// ---------------------------------------------------------------- compose (the hydo-compose crate)

pub fn cmd_compose(ctx: &Ctx, argv: &[String]) -> i32 {
    if argv.is_empty() || argv[0] == "-h" || argv[0] == "--help" {
        die("usage: hydo compose <docker-compose.yaml> [--out hydo.yaml] [--images-dir DIR] [--env-file F] \
             [--profile P] [--use-env] [--no-resolve] [--lock FILE] [--no-build] [--docker CLI] [--from-docker] \
             [--base FILE] [--replace]");
    }
    // Milestone 489 (tentative number): a first import whose images are here already (built
    // locally, saved from Docker, or fetched before) gets guest.clock_jitter: true when one of
    // their programs gathers entropy from the clock
    let out = compose_out(argv);
    let existed = Path::new(&out).exists();
    let rc = hydo_compose::main_clock(argv, ctx.config.cli.init_clock_start);
    if rc == 0 && !existed {
        compose_clock_jitter(ctx, &out);
    }
    rc
}

/// The manifest that `hydo compose` writes: `--out` / `-o`, else `hydo.yaml`.
fn compose_out(argv: &[String]) -> String {
    let mut it = argv.iter();
    let mut out = "hydo.yaml".to_string();
    while let Some(a) = it.next() {
        if a == "--out" || a == "-o" {
            if let Some(v) = it.next() {
                out = v.clone();
            }
        } else if let Some(v) = a.strip_prefix("--out=") {
            out = v.to_string();
        }
    }
    out
}

/// Milestone 489 (tentative number): the programs of the new manifest `out` that gather entropy
/// from the clock ([`hydo_build::entropy`]), read from its images when they are all here; when
/// one is found, `guest.clock_jitter: true` with a comment that names it. Images that are not
/// here yet are read by `hydo build --check` later, and `hydo onboard --auto` sets the key then.
pub(crate) fn compose_clock_jitter(ctx: &Ctx, out: &str) {
    let arch = if ctx.platform == crate::ctx::Platform::Mac {
        "arm64"
    } else {
        "x86_64"
    };
    let bctx = hydo_build::Ctx::standalone(ctx.config.build.clone());
    let Ok(found) = hydo_build::entropy::find_in_manifest(&bctx, out, arch) else {
        return;
    };
    let Some(first) = found.iter().min_by_key(|f| f.what.rank()) else {
        return;
    };
    let brief = first.brief();
    let Some(t) = std::fs::read_to_string(out).ok().and_then(|text| {
        crate::autogen::set_clock_jitter(&text, &hydo_build::entropy::comment(&brief))
    }) else {
        return;
    };
    if std::fs::write(out, t).is_ok() {
        println!(
            "hydo: compose: {brief}, a program that gathers entropy from the clock: guest.clock_jitter: true in {out}, so that each read of the guest's clock moves it by a seeded amount"
        );
    }
}

// ---------------------------------------------------------------- guide, skill, init (the hydo-agents crate)

pub fn cmd_agents(ctx: &Ctx, cmd: &str, argv: &[String]) -> i32 {
    hydo_agents::run_with(cmd, argv, &ctx.root, ctx.config.cli.init_clock_start)
}

#[cfg(test)]
mod tests {
    use super::{failing_step, left_out_note, with_recording, without_recording};

    /// Milestone 267: the recording replay records the step whose test the violation names.
    #[test]
    fn a_recording_replay_records_the_step_that_failed() {
        let v = "VIOLATION [browser.no_page_errors] The page /memos/<id> left a promise rejection \
                 unhandled during the test \"walk step 2\": TypeError";
        assert_eq!(failing_step(v), Some(2));
        assert_eq!(
            failing_step("VIOLATION [api.order_placed_once] took effect 3 times"),
            None
        );
        let s = "disk=none dseed=1 | run T=1:-2592000 I=fc8214f2a80db679,x3.0-11";
        assert_eq!(
            with_recording(s, Some(2)).as_deref(),
            Some("disk=none dseed=1 | run T=1:-2592000 I=fc8214f2a80db679,x3.0-11,rec2")
        );
        assert_eq!(
            with_recording(s, None).as_deref(),
            Some("disk=none dseed=1 | run T=1:-2592000 I=fc8214f2a80db679,x3.0-11,rec")
        );
        assert_eq!(with_recording("disk=none | run I=1,rec3", Some(1)), None);
        assert_eq!(with_recording("disk=none | run K=a@1+1", Some(1)), None);
    }

    /// Milestone 270: a recording replays the actions of its schedule without `rec`, and its
    /// line names each action it could not repeat.
    #[test]
    fn a_recording_replay_repeats_the_walk_without_recording() {
        for (rec, plain) in [
            (
                "disk=none dseed=1 | run X=memos@4~3000 I=8690c91dedf1a78f,rec4",
                "disk=none dseed=1 | run X=memos@4~3000 I=8690c91dedf1a78f",
            ),
            (
                "disk=none | run I=a0d28305209409f6,n7,x0.0-6,rec T=1:5",
                "disk=none | run I=a0d28305209409f6,n7,x0.0-6 T=1:5",
            ),
        ] {
            assert_eq!(without_recording(rec).as_deref(), Some(plain));
            let back = with_recording(plain, None).unwrap();
            assert_eq!(without_recording(&back).as_deref(), Some(plain));
        }
        assert_eq!(without_recording("disk=none | run I=1"), None);
        assert_eq!(without_recording("disk=none | run K=a@1+1"), None);
        assert_eq!(
            left_out_note("hydo-web: walk 4.7: click button \"Copy link\"\n"),
            ""
        );
        let console =
            "hydo-web: walk 4.7: click button \"Copy link\": not on the page within 10 s\n\
                       hydo-web: walk-act 4.7 {\"do\":\"click\",\"missing\":true}\n";
        assert_eq!(
            left_out_note(console),
            "; it could not repeat 1 action of the failing run and left it out (action 4.7: \
             click button \"Copy link\": not on the page within 10 s)"
        );
    }
}

#[cfg(test)]
mod side_by_side_tests {
    use super::side_by_side;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Milestone 504 (tentative number): the replays run at most `k` at once, and their answers
    /// come in the jobs' order whichever ends first.
    #[test]
    fn at_most_k_at_once_in_order() {
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let got = side_by_side((0..7u64).collect(), 3, |i| {
            let n = now.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(30 * (7 - i)));
            now.fetch_sub(1, Ordering::SeqCst);
            i * 10
        });
        assert_eq!(got, vec![0, 10, 20, 30, 40, 50, 60]);
        assert!(most.load(Ordering::SeqCst) <= 3);
        assert!(most.load(Ordering::SeqCst) >= 2, "side by side");
        assert_eq!(side_by_side(vec![1, 2], 1, |x| x + 1), vec![2, 3]);
        assert!(side_by_side(Vec::<u8>::new(), 4, |x| x).is_empty());
    }
}
