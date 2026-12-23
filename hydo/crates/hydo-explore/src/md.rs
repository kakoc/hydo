//! report.md, the exploration's report for people: a view of `exploration.json` (the results
//! format), made only from the document, so `hydo report` prints the same text from the file.

use crate::py::{dumps_line, fl, head};
use crate::report::cell;
use crate::results::{render_liveness, render_properties};
use hydo_results::{Exploration, Failure};
use serde_json::{json, Map, Value};

/// The summary as rows, in the order the report and the printed summary line show them.
pub fn summary_rows(doc: &Exploration) -> Vec<(String, Value)> {
    let s = &doc.summary;
    let e = &doc.engine;
    let mut r: Vec<(String, Value)> = Vec::new();
    let mut put = |k: &str, v: Value| r.push((k.to_string(), v));
    let f = |x: Option<f64>| fl(x.unwrap_or(0.0));
    if doc.mode == "branch" {
        put("schedules", json!(s.schedules));
        put("branch_points", json!(s.branch_points.unwrap_or(0)));
        put("runs", json!(s.runs.unwrap_or(0)));
        put(
            "variants_per_point",
            json!(s.variants_per_point.unwrap_or(0)),
        );
        put("tjpm", json!(s.tjpm.unwrap_or(0)));
        put("sweep_wall_s", f(s.sweep_wall_s));
        put("runs_per_hour", f(s.runs_per_hour));
        put("mean_run_s", f(s.mean_run_s));
        put("failures", json!(s.failures));
        put(
            "reproduced_standalone",
            json!(s.reproduced_standalone.unwrap_or(0)),
        );
        put(
            "timing_only_failures",
            json!(s.timing_only_failures.unwrap_or(0)),
        );
        put("total_wall_s", f(s.total_wall_s));
    } else {
        put("schedules", json!(s.schedules));
        put("strategy", json!(doc.config.strategy));
        put("image", json!(doc.image.path));
        put("workers", json!(e.workers.unwrap_or(0)));
        put("sweep_wall_s", f(s.sweep_wall_s));
        put("runs_per_hour", f(s.runs_per_hour));
        put("mean_run_s", f(s.mean_run_s));
        put("worker_boot_s", f(s.worker_boot_s));
        put("total_wall_s", f(s.total_wall_s));
        put("failures", json!(s.failures));
        // Milestone 400: the failures of known findings, neither re-run nor shrunk
        if let Some(n) = s.known {
            put("known", json!(n));
        }
        // release 0.13.0's docs review: the failures that ran again and repeated, and how many
        // ran again when Milestone 450's one re-run per finding and class left some out
        let (n, replayed, repeated) = hydo_results::replay_counts(&doc.failures);
        if doc.failures.is_empty() {
            put("reproduced", json!(s.reproduced.unwrap_or(0)));
        } else {
            put("reproduced", json!(repeated));
            if replayed < n {
                put("replayed", json!(replayed));
            }
        }
        if let Some(n) = s.repro_runs {
            put("repro_runs", json!(n));
        }
        if let Some(Value::Object(info)) = doc.freeze_sweep.as_ref().and_then(|x| x.get("summary"))
        {
            for (k, v) in info {
                put(k, v.clone());
            }
        }
        if let Some(q) = s.quiet_wait_s {
            put("quiet_wait_s", fl(q));
        }
        if let Some(c) = s.cache_hits {
            put("cache_hits", json!(c));
        }
        // Milestone 339: runs answered by an earlier run of the same schedule
        if let Some(c) = s.repeats {
            put("repeats", json!(c));
        }
        if let Some(q) = s.repeats_saved_s {
            put("repeats_saved_s", fl(q));
        }
    }
    if e.ram_mib.is_some_and(|m| m != 1024) {
        put("ram_mib", json!(e.ram_mib));
    }
    if e.vcpus.is_some_and(|v| v != 1) {
        put("vcpus", json!(e.vcpus));
    }
    if e.cpu.as_deref().is_some_and(|c| c != "v2") {
        put("cpu", json!(e.cpu));
    }
    if let Some(k) = &e.guest_kernel {
        put("guest_kernel", json!(k));
    }
    if let Some(n) = s.error_kinds_new {
        put("error_kinds_new", json!(n));
    }
    if let Some(n) = s.runs_with_new_error_kinds {
        put("runs_with_new_error_kinds", json!(n));
    }
    if let Some(n) = s.vacuous_passes {
        put("vacuous_passes", json!(n));
    }
    if let Some(n) = s.unfired_reactions {
        put("unfired_reactions", json!(n));
    }
    if let Some(n) = s.refused {
        put("refused", json!(n));
    }
    // M209: a steered search's best value and its first failure (absent for other explorations)
    if let Some(st) = &doc.steer {
        put("steer", json!(format!("{} {}", st.goal, st.id)));
        put("steer_mutants", json!(st.mutants));
        put("steer_best", st.best.map(fl).unwrap_or(Value::Null));
        put(
            "steer_first_failure",
            st.first_failure.map(|n| json!(n)).unwrap_or(Value::Null),
        );
    }
    r
}

/// The one-line summary the explorer prints when it finishes.
pub fn summary_line(doc: &Exploration) -> String {
    let m: Map<String, Value> = summary_rows(doc).into_iter().collect();
    dumps_line(&Value::Object(m))
}

fn table(doc: &Exploration, l: &mut Vec<String>) {
    l.push("| | |".into());
    l.push("|---|---|".into());
    for (k, v) in summary_rows(doc) {
        l.push(format!("| {k} | {} |", cell(&v)));
    }
}

fn class(f: &Failure) -> String {
    f.run.class.clone().unwrap_or_default()
}

/// The parts of a merged exploration (`hydo explore --merge`, Milestone 304), each with its
/// seeds, its machine and its wall time; nothing for an exploration that ran in one piece.
pub fn parts_md(doc: &Exploration) -> Vec<String> {
    if doc.shards.is_empty() {
        return Vec::new();
    }
    let mut l: Vec<String> = [
        "",
        "## Parts (hydo explore --merge)",
        "",
        "Each part ran on its own machine. A failure was re-run and shrunk there, so its \
         fingerprints compare only with that machine's runs; verdicts and signatures compare \
         across parts.",
        "",
        "| part | seeds | schedules | failures | host CPU | workers | wall time |",
        "|---|---|---|---|---|---|---|",
    ]
    .map(String::from)
    .to_vec();
    for s in &doc.shards {
        l.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            s.index.map(|i| i.to_string()).unwrap_or_else(|| "-".into()),
            s.seeds,
            s.schedules,
            s.failures,
            s.host_cpu
                .as_ref()
                .map(|c| if c.model.is_empty() {
                    c.vendor.clone()
                } else {
                    c.model.clone()
                })
                .unwrap_or_else(|| "-".into()),
            s.workers
                .map(|w| w.to_string())
                .unwrap_or_else(|| "-".into()),
            s.total_wall_s
                .map(|w| format!("{w} s"))
                .unwrap_or_else(|| "-".into()),
        ));
    }
    if let Some(m) = &doc.missing_seeds {
        l.push(String::new());
        l.push(format!("No part explored the seeds {m}."));
    }
    if let Some(m) = &doc.unrun_seeds {
        l.push(String::new());
        l.push(format!(
            "The parts of the seeds {m} could not run a schedule, so their seeds count as not \
             run, not as failures:"
        ));
        for s in doc.shards.iter().filter(|s| s.could_not_run.is_some()) {
            l.push(format!(
                "- seeds {}: {}",
                s.seeds,
                s.could_not_run.as_deref().unwrap_or("")
            ));
        }
    }
    l
}

/// The exploration's folder, as its command line named it (`--out`).
pub fn out_dir(doc: &Exploration) -> Option<String> {
    let a = &doc.config.argv;
    a.iter().enumerate().find_map(|(i, x)| {
        if x == "--out" {
            a.get(i + 1).cloned()
        } else {
            x.strip_prefix("--out=").map(String::from)
        }
    })
}

/// The command that runs a minimal schedule once into a run directory of its own,
/// `<exploration>/runs/seed-<n>`, for `hydo inspect` (Milestone 324: an exploration keeps no
/// run directory, so `hydo inspect diagnose` of its folder found no result.json). It is the
/// "by hand" line with the engine named on Linux and `--out`.
pub fn run_dir_command(doc: &Exploration, v: &hydo_results::Shrink) -> Option<String> {
    let by_hand = v.repro_command.as_deref()?.trim_matches('`');
    let rest = by_hand.strip_prefix("hydo run ")?;
    let out = out_dir(doc)?;
    let engine = match doc.engine.backend.as_deref() {
        Some("hvx") if !rest.starts_with("--backend ") => "--backend hvx ",
        _ => "",
    };
    let dir = format!("{}/runs/seed-{}", out.trim_end_matches('/'), v.from_seed);
    let dir = if dir.contains(' ') {
        format!("'{dir}'")
    } else {
        dir
    };
    Some(format!("hydo run {engine}{rest} --out {dir}"))
}

/// Milestone 533 (tentative number): the heading of the failures of a failing disk in report.md
/// ([`crate::advice::FAILING_DISK`]), and the sentence under it.
pub const DISK_HEAD: &str = "Expected under a failing disk";
pub const DISK_LEAD: &str = "In these runs hydo made the disk fail: it returned errors, threw \
     away writes it had confirmed, or damaged data. Most systems stop or lose data then, so each \
     is a bug only if your system must survive such a disk.";

/// report.md of an exploration document.
pub fn report(doc: &Exploration) -> String {
    if doc.mode == "branch" {
        return branch_report(doc);
    }
    let mut l: Vec<String> = vec!["# Explorer report".into(), String::new()];
    table(doc, &mut l);
    l.extend(parts_md(doc));
    if let Some(t) = &doc.turn_sweep {
        let kvm = doc.engine.backend.as_deref() == Some("kvm");
        l.extend(turn_sweep_md(t, kvm));
    }
    if let Some(s) = &doc.steer {
        l.extend(steer_md(s));
    }
    let mut by: std::collections::BTreeMap<(String, String), Vec<&Failure>> = Default::default();
    for f in &doc.failures {
        by.entry((class(f), f.signature.clone()))
            .or_default()
            .push(f);
    }
    // Milestone 533 (tentative number): the classes of a failing disk after the others, in a
    // table of their own, as `hydo report` lists their problems after those of a working disk
    let (disk, honest): (Vec<_>, Vec<_>) = by
        .into_iter()
        .partition(|((c, _), _)| crate::advice::failing_disk(c));
    l.extend(["", "## Failures by class and signature", ""].map(String::from));
    let rows = |l: &mut Vec<String>, groups: &[((String, String), Vec<&Failure>)]| {
        l.push("| class | signature | runs | seeds | reproduced |".into());
        l.push("|---|---|---|---|---|".into());
        for ((c, sig), fs) in groups {
            l.push(format!(
                "| {c} | `{sig}` | {} | {} | {} |",
                fs.len(),
                fs.iter()
                    .take(8)
                    .map(|f| f.run.seed.map(|s| s.to_string()).unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(" "),
                reproduced_cell(fs)
            ));
        }
    };
    if !honest.is_empty() || disk.is_empty() {
        rows(&mut l, &honest);
    }
    if !disk.is_empty() {
        if !honest.is_empty() {
            l.push(String::new());
        }
        l.push(format!("### {DISK_HEAD}"));
        l.push(String::new());
        l.push(DISK_LEAD.into());
        l.push(String::new());
        rows(&mut l, &disk);
    }
    let by: Vec<((String, String), Vec<&Failure>)> = honest.into_iter().chain(disk).collect();
    // Milestone 450 (tentative number): the failures that were not run again
    let same: Vec<&Failure> = doc
        .failures
        .iter()
        .filter(|f| f.same_as.is_some())
        .collect();
    if !same.is_empty() {
        l.push(String::new());
        l.push(format!(
            "{} of these failures {} not run again, because an earlier failure of the same finding \
             and class was run again and repeated (seed {}); `hydo explore --repro-each` runs every \
             failure again.",
            same.len(),
            if same.len() == 1 { "was" } else { "were" },
            same.iter()
                .map(|f| format!(
                    "{} as {}",
                    f.run.seed.map(|s| s.to_string()).unwrap_or_default(),
                    f.same_as.map(|s| s.to_string()).unwrap_or_default()
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    l.extend(failure_outputs(&by));
    l.extend(["", "## Minimal reproducers", ""].map(String::from));
    let turns_re = regex::Regex::new(r"(?:^|\s)(?:qs?|qb)=").expect("p");
    // Milestone 533 (tentative number): the shrinks whose minimal schedule has a failing disk
    // after the others, under a heading of their own; the class of the minimal schedule decides
    let min_class =
        |v: &hydo_results::Shrink| v.min_class.clone().unwrap_or_else(|| v.class.clone());
    let mut shrinks: Vec<&hydo_results::Shrink> = doc.shrinks.iter().collect();
    shrinks.sort_by_key(|v| crate::advice::failing_disk(&min_class(v)));
    let mut disk_said = false;
    for v in shrinks {
        let c = &v.class;
        let mc = min_class(v);
        if crate::advice::failing_disk(&mc) && !disk_said {
            l.push(format!(
                "## Minimal reproducers, {}",
                DISK_HEAD.to_lowercase()
            ));
            l.push(String::new());
            disk_said = true;
        }
        let hd = if mc == *c {
            mc.clone()
        } else {
            format!("{mc} (found as {c}; the minimal schedule needs only {mc})")
        };
        let minimal = &v.minimal;
        l.push(format!("### {hd}: `{}`", v.signature));
        l.push(String::new());
        l.push(format!(
            "- from seed {}, {} shrink runs",
            v.from_seed, v.tries
        ));
        if let Some(fk) = &v.fault_kinds {
            l.push(format!("- the failure's fault kinds: {fk}"));
        }
        l.push(format!("- minimal schedule: `{minimal}`"));
        l.push(format!(
            "- needs a tick-timing change: {}",
            if minimal.contains(" tj") { "yes" } else { "no" }
        ));
        if let Some(cmp) = v.composition.as_ref().filter(|x| !x.is_empty()) {
            l.push(format!("- composition (test composer, W=): {cmp}"));
        }
        if v.stable.as_ref().is_some_and(|x| !x.is_empty()) {
            let st = v.stable_schedule.as_deref();
            l.push(format!(
                "- stable form (commands by id; `hydo save` writes it): {}",
                if st == Some(minimal.as_str()) {
                    "the minimal schedule".to_string()
                } else {
                    format!(
                        "`{}` ({})",
                        st.unwrap_or("None"),
                        v.stable_note.clone().unwrap_or_default()
                    )
                }
            ));
        }
        if doc.engine.vcpus.is_some_and(|n| n > 1) {
            let host = minimal.split('|').next().unwrap_or("");
            l.push(format!(
                "- needs vCPU turn lengths: {}",
                if turns_re.is_match(host) { "yes" } else { "no" }
            ));
        }
        l.push(format!(
            "- verdict: `{}`",
            v.min_verdict.clone().unwrap_or_else(|| "None".into())
        ));
        let fp = |i: usize| {
            v.confirmations
                .get(i)
                .and_then(|c| c.fp.clone())
                .unwrap_or_else(|| "None".into())
        };
        if v.confirmed_without_fingerprint() {
            // hvx's TIMEOUT and the Mac's and KVM's exit budget: the runs end at the engine's
            // limit, before the end state is
            // hashed, so the two zeros compare nothing (Milestone 341)
            l.push(format!(
                "- fingerprint, two runs: none (`{}` / `{}`): each run ended at the engine's limit (hvx's wall time, the exit budget of the Mac and KVM engines) before its end state was hashed, so only the verdicts repeat",
                fp(0),
                fp(1)
            ));
        } else {
            l.push(format!(
                "- fingerprint, two runs: `{}` / `{}` ({})",
                fp(0),
                fp(1),
                if v.identical {
                    "identical"
                } else {
                    "DIFFERENT"
                }
            ));
        }
        l.push(format!(
            "- by hand: {}",
            v.repro_command.clone().unwrap_or_default()
        ));
        if let Some(c) = run_dir_command(doc, v) {
            l.push(format!("- a run directory for `hydo inspect`: `{c}`"));
        }
        l.push(String::new());
    }
    l.extend(not_shrunk_md(doc));
    l.extend(known_md(doc));
    l.extend(
        [
            "## Property table over every schedule (hydo guide sdks)",
            "",
        ]
        .map(String::from),
    );
    match &doc.properties {
        None => l.extend(
            [
                "The guest emitted no HYDO-ASSERT records (an image built without the assertion SDK).",
                "",
            ]
            .map(String::from),
        ),
        Some(t) => {
            l.push("```".into());
            l.push(render_properties(t).trim_end().to_string());
            l.push("```".into());
            l.push(String::new());
            l.extend(render_liveness(&doc.liveness));
        }
    }
    if let Some(ek) = &doc.error_kinds {
        l.extend(hydo_errors::report_md_of(ek));
    }
    l.join("\n") + "\n"
}

/// Milestone 387: the problems whose shrink has not ended, each with its first failing run's
/// schedule and the command that replays it; nothing when every shrink ended.
pub fn not_shrunk_md(doc: &Exploration) -> Vec<String> {
    use hydo_results::shrink_state;
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut l: Vec<String> = Vec::new();
    for f in &doc.failures {
        if !shrink_state::is_open(f.shrink_state.as_deref()) {
            continue;
        }
        let g = (
            crate::advice::shrink_group(&class(f)).to_string(),
            f.signature.clone(),
        );
        if seen.contains(&g) {
            continue;
        }
        seen.push(g);
        if l.is_empty() {
            l.extend(["## Not shrunk yet", ""].map(String::from));
            l.push(
                "These problems show their first failing run. `hydo shrink <this folder> \
                 --problem N` shrinks one (N as `hydo report` numbers it)."
                    .into(),
            );
            l.push(String::new());
        }
        l.push(format!("### {}: `{}`", class(f), f.signature));
        l.push(String::new());
        l.push(format!(
            "- seed {}, {}",
            f.run.seed.map(|s| s.to_string()).unwrap_or_default(),
            if f.shrink_state.as_deref() == Some(shrink_state::SHRINKING) {
                "the explorer was shrinking it when it wrote this report"
            } else {
                "its shrink waits for `hydo shrink`"
            }
        ));
        l.push(format!("- schedule: `{}`", f.run.schedule));
        l.push(format!("- verdict: `{}`", f.run.verdict.text));
        if let Some(c) = &f.repro_command {
            l.push(format!("- by hand: {c}"));
        }
        l.push(String::new());
    }
    l
}

/// Milestone 400: the failures of known findings (`hydo explore --known-findings`), one entry
/// per key with its runs; nothing when there is none.
pub fn known_md(doc: &Exploration) -> Vec<String> {
    let mut keys: Vec<(&hydo_results::KnownFinding, Vec<&Failure>)> = Vec::new();
    for f in &doc.failures {
        let Some(k) = &f.known else { continue };
        match keys.iter_mut().find(|(x, _)| x.key == k.key) {
            Some((_, v)) => v.push(f),
            None => keys.push((k, vec![f])),
        }
    }
    if keys.is_empty() {
        return Vec::new();
    }
    let mut l: Vec<String> = ["## Known findings, not shrunk", ""]
        .map(String::from)
        .to_vec();
    l.push(
        "The file of `--known-findings` names these findings, so the explorer counted their \
         failures and neither re-ran nor shrank them."
            .into(),
    );
    l.push(String::new());
    for (k, fs) in keys {
        let seeds: Vec<String> = fs
            .iter()
            .filter_map(|f| f.run.seed.map(|s| s.to_string()))
            .collect();
        l.push(format!("### `{}`: `{}`", k.key, fs[0].signature));
        l.push(String::new());
        l.push(format!("- why it is known: {}", k.reason));
        l.push(format!(
            "- {} run{} (seed{} {})",
            fs.len(),
            if fs.len() == 1 { "" } else { "s" },
            if seeds.len() == 1 { "" } else { "s" },
            seeds.join(", ")
        ));
        l.push(format!("- first schedule: `{}`", fs[0].run.schedule));
        if let Some(c) = &fs[0].repro_command {
            l.push(format!("- by hand: {c}"));
        }
        l.push(String::new());
    }
    l
}

/// `--sweep turns` (M205): the boundaries with both neighbours, then every length run.
/// The steered search's section (M209).
fn steer_md(s: &hydo_results::SteerSearch) -> Vec<String> {
    let v = |x: f64| {
        if x.fract() == 0.0 && x.abs() < 1e15 {
            format!("{}", x as i64)
        } else {
            format!("{x}")
        }
    };
    let what = match &s.pattern {
        Some(p) => format!("the first capture group of `{p}` in the consoles"),
        None => format!("the SDK's `HYDO-STEER` records of `{}`", s.id),
    };
    let mut l = vec![
        String::new(),
        "## Steered search (`--steer`)".into(),
        String::new(),
        format!(
            "The value: {what}, the {} of each run (goal `{}`). {} runs: {} random schedules and {} mutants \
             ({} mutants per 1000 schedules once the corpus had an entry, rounds of {}, a corpus of {}). \
             {} runs reported a value.",
            if s.goal == "max" { "largest" } else { "smallest" },
            s.goal,
            s.runs,
            s.random,
            s.mutants,
            s.mix_permille,
            s.batch,
            s.corpus_max,
            s.with_value
        ),
        String::new(),
    ];
    match (s.first_failure, &s.first_failure_tag) {
        (Some(n), Some(t)) => l.push(format!(
            "The first failure is run {n} (`{t}`), value {}.{}",
            s.first_failure_value
                .map(v)
                .unwrap_or_else(|| "none".into()),
            if s.stopped {
                " The search stopped after its round."
            } else {
                ""
            }
        )),
        _ => l.push(format!("No run failed in {} runs.", s.runs)),
    }
    l.push(String::new());
    if !s.progress.is_empty() {
        l.push("Every run whose value was better than every earlier run's:".into());
        l.push(String::new());
        l.push("| run | tag | value | schedule |".into());
        l.push("|---|---|---|---|".into());
        for p in &s.progress {
            l.push(format!(
                "| {} | {} | {} | `{}` |",
                p.run,
                p.tag,
                v(p.value),
                p.schedule.replace('|', "\\|")
            ));
        }
        l.push(String::new());
    }
    l
}

fn turn_sweep_md(t: &hydo_results::TurnSweep, kvm: bool) -> Vec<String> {
    let amount = |n| crate::turns::amount(n, kvm);
    let mut l = vec![
        String::new(),
        "## vCPU turn lengths (`--sweep turns`)".into(),
        String::new(),
        format!(
            "The schedule `{}` ran with every turn length `q=` of a grid of {} lengths from {} to {}; \
             each pair of neighbouring lengths with different verdict kinds was bisected until they were at most {} apart.",
            t.base, t.grid, t.lo, amount(t.hi), amount(t.resolution)
        ),
        String::new(),
    ];
    if t.boundaries.is_empty() {
        l.push("No boundary: every length gave the same verdict kind.".into());
        l.push(String::new());
    }
    for b in &t.boundaries {
        l.push(format!(
            "### Boundary between q={} ({}) and q={} ({})",
            b.below.q, b.below.kind, b.above.q, b.above.kind
        ));
        l.push(String::new());
        let fps = |p: &hydo_results::TurnPoint, i: usize| {
            format!(
                "`{}` / `{}`",
                p.fp.as_deref().unwrap_or("None"),
                b.reproductions
                    .get(i)
                    .and_then(|r| r.fp.as_deref())
                    .unwrap_or("None")
            )
        };
        for (i, p, cmd) in [
            (0, &b.below, &b.below_command),
            (1, &b.above, &b.above_command),
        ] {
            l.push(format!(
                "- q={}: `{}`, fingerprint, two runs: {}",
                p.q,
                p.verdict.as_deref().unwrap_or("None"),
                fps(p, i)
            ));
            if let Some(c) = cmd {
                l.push(format!("  - by hand: {c}"));
            }
        }
        l.push(format!(
            "- reproduced: {}",
            if b.reproduced { "yes" } else { "NO" }
        ));
        l.push(String::new());
    }
    l.push("| q | verdict kind | fingerprint |".into());
    l.push("|---|---|---|".into());
    for p in &t.points {
        l.push(format!(
            "| {} | {} | `{}` |",
            p.q,
            p.kind,
            p.fp.as_deref().unwrap_or("None")
        ));
    }
    l
}

fn branch_report(doc: &Exploration) -> String {
    let marker = doc.config.branch_marker.clone().unwrap_or_default();
    let mut l = vec![
        format!("# Branch report (marker `{marker}`)"),
        String::new(),
    ];
    table(doc, &mut l);
    l.extend(
        [
            "",
            "## Failures",
            "",
            "| run | class | timing only | verdict | reproduced standalone |",
            "|---|---|---|---|---|",
        ]
        .map(String::from),
    );
    for f in &doc.failures {
        l.push(format!(
            "| {} | {} | {} | `{}` | {} |",
            f.run.tag.clone().unwrap_or_default(),
            class(f),
            if f.timing_only == Some(true) {
                "yes"
            } else {
                "no"
            },
            head(&f.run.verdict.text, 90),
            if f.reproduced { "yes" } else { "NO" }
        ));
    }
    l.join("\n") + "\n"
}

/// A run document as text for people (`hydo report <run dir>`).
/// A failing check's output before its last line (`details.output`, Milestone 225), one line
/// each after `prefix`, and how many earlier lines were left out.
pub fn output_lines(f: &hydo_results::Finding, prefix: &str) -> Vec<String> {
    let Some(Value::Array(ls)) = f.details.get("output") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(n) = f.details.get("output_omitted").and_then(Value::as_u64) {
        out.push(format!("{prefix}({n} earlier lines left out)"));
    }
    out.extend(
        ls.iter()
            .map(|x| format!("{prefix}{}", x.as_str().unwrap_or(""))),
    );
    out
}

/// The failing checks' output of the first failure of each signature (Milestone 225), in the
/// order of the failures table. Empty when no failure has any.
fn failure_outputs(by: &[((String, String), Vec<&Failure>)]) -> Vec<String> {
    let mut l = Vec::new();
    for ((c, sig), fs) in by {
        let Some(f) = fs.first() else { continue };
        let mut body = Vec::new();
        let mut shown: Vec<&str> = Vec::new();
        for x in &f.run.findings {
            let o = output_lines(x, "    ");
            // a check is an invariant and an assertion property: its output once
            if !o.is_empty() && !shown.contains(&x.id.as_str()) {
                shown.push(&x.id);
                body.push(format!("- `{}`:", x.id));
                body.push(String::new());
                body.extend(o);
                body.push(String::new());
            }
        }
        if body.is_empty() {
            continue;
        }
        l.push(format!(
            "### {c}: `{sig}` (seed {})",
            f.run.seed.map(|s| s.to_string()).unwrap_or_default()
        ));
        l.push(String::new());
        l.extend(body);
    }
    if !l.is_empty() {
        let mut h = vec![
            String::new(),
            "## Output of the failing checks".into(),
            String::new(),
            "The lines each failing check printed before its last line, in the first run of each signature.".into(),
            String::new(),
        ];
        h.extend(l);
        return h;
    }
    l
}

pub fn run_report(r: &hydo_results::Run) -> String {
    let mut l = vec![
        format!("schedule: {}", r.schedule),
        format!("verdict:  {}", r.verdict.text),
        format!(
            "fp={}{}",
            r.fingerprints.fp,
            r.fingerprints
                .wfp
                .as_ref()
                .map(|w| format!(" wfp={w}"))
                .unwrap_or_default()
        ),
    ];
    if let Some(i) = &r.image {
        l.push(format!(
            "image:    {}{}",
            i.path,
            i.sha256
                .as_ref()
                .map(|s| format!(" (sha256 {})", head(s, 16)))
                .unwrap_or_default()
        ));
    }
    if r.findings.is_empty() {
        l.push("findings: none".into());
    } else {
        l.push(format!("findings: {}", r.findings.len()));
        for f in &r.findings {
            l.push(format!(
                "  {:<13} {:<9} {}  {}",
                f.kind,
                f.status,
                f.id,
                head(&f.message, 120)
            ));
            l.extend(output_lines(f, "    | "));
        }
    }
    for m in &r.messages {
        l.push(String::new());
        l.extend(messages_lines(m));
    }
    if let Some(t) = &r.properties {
        l.push(String::new());
        l.push(render_properties(t).trim_end().to_string());
    }
    l.join("\n") + "\n"
}

/// A messages check of a run for people: each claim's status, then the measures in a few lines.
pub fn messages_lines(m: &hydo_results::MessagesCheck) -> Vec<String> {
    let mut l = vec![format!("messages check {} (history {}):", m.id, m.history)];
    if let Some(e) = &m.error {
        l.push(format!("  error: {e}"));
        return l;
    }
    for c in &m.claims {
        l.push(format!(
            "  {:<13} {:<9} judged {}, undecided {}{}",
            c.claim,
            c.status,
            c.judged,
            c.undecided,
            if c.status == "held" {
                String::new()
            } else {
                format!(": {}", head(&c.summary, 160))
            }
        ));
    }
    let Some(x) = &m.measures else { return l };
    let get = |b: &Option<std::collections::BTreeMap<String, u64>>, k: &str| {
        b.as_ref()
            .and_then(|b| b.get(k).copied())
            .unwrap_or_default()
    };
    l.push(format!(
        "  sends: {} ok, {} failed, {} unknown ({} recovered); lost {}; unexpected {}, aborted {}",
        get(&x.sends, "ok"),
        get(&x.sends, "fail"),
        get(&x.sends, "info"),
        get(&x.sends, "recovered"),
        x.lost
            .as_ref()
            .map(|v| v.iter().map(|g| g.count).sum::<u64>())
            .unwrap_or_default(),
        x.unexpected.unwrap_or_default(),
        x.aborted.unwrap_or_default()
    ));
    if let Some(d) = &x.deliveries {
        l.push(format!(
            "  deliveries: {} of {} messages, duplicate rate {}, at most {} of one; redeliveries {}",
            d.total,
            d.messages,
            d.duplicate_rate,
            d.max_per_message,
            x.redeliveries
                .as_ref()
                .map(|r| r
                    .iter()
                    .filter(|(_, n)| **n > 0)
                    .map(|(k, n)| format!("{k} {n}"))
                    .collect::<Vec<_>>()
                    .join(", "))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "none".into())
        ));
    }
    if let Some(lat) = x.latency.as_ref().and_then(|t| t.get("first_delivery")) {
        let q: Vec<String> = lat
            .iter()
            .filter(|(k, _)| k.as_str() != "count")
            .map(|(k, v)| format!("{k} {v} ms"))
            .collect();
        l.push(format!(
            "  first delivery after the send: {} measured{}",
            lat.get("count").copied().unwrap_or_default(),
            if q.is_empty() {
                String::new()
            } else {
                format!(", {}", q.join(", "))
            }
        ));
    }
    for r in x.reorders.iter().flatten() {
        l.push(format!(
            "  reorders in {}/{}: {} inverted pairs, largest distance {}",
            r.channel, r.group, r.inverted_pairs, r.max_distance
        ));
    }
    l
}

/// The "reproduced" cell of a class and signature: the re-runs that gave the run's fingerprint
/// of the failures that ran again (release 0.13.0's docs review: a failure that was not run again,
/// `same_as` or `--repro 0`, is not counted as reproduced).
fn reproduced_cell(fs: &[&Failure]) -> String {
    let (n, replayed, repeated) = hydo_results::replay_counts(fs.iter().copied());
    if n == 0 {
        "known finding".to_string()
    } else if replayed == 0 {
        "not run again".to_string()
    } else if replayed == n {
        format!("{repeated}/{n}")
    } else {
        format!("{repeated}/{replayed} run again")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_results::{Run, Shrink, Verdict};

    fn failure(seed: i64, class: &str, schedule: &str, verdict: &str) -> Failure {
        let mut run = Run::new(
            schedule,
            Verdict {
                kind: "violation".into(),
                text: format!("HYDO-ORACLE: {verdict}"),
                ..Default::default()
            },
            "0123456789abcdef",
        );
        run.seed = Some(seed);
        run.class = Some(class.into());
        Failure {
            signature: verdict.into(),
            reproduced: true,
            run,
            ..Default::default()
        }
    }

    /// Milestone 533 (tentative number): the failures and the minimal reproducers of a failing
    /// disk come after the others, under a heading of their own; the class of the minimal
    /// schedule decides a reproducer's place.
    #[test]
    fn a_failing_disk_comes_after_a_working_one() {
        let doc = Exploration {
            failures: vec![
                failure(
                    1,
                    "corrupted-files",
                    "disk=none | run G=app@3:flip",
                    "VIOLATION [a] bad",
                ),
                failure(
                    2,
                    "durable-defaults",
                    "disk=cut | run C=4",
                    "VIOLATION [b] lost",
                ),
                failure(3, "io-errors", "disk=ioerr:1 | run", "ERROR app stopped"),
            ],
            shrinks: vec![
                Shrink {
                    class: "io-errors".into(),
                    signature: "ERROR app stopped".into(),
                    minimal: "disk=ioerr:1 | run".into(),
                    ..Default::default()
                },
                Shrink {
                    class: "lying-disk".into(),
                    min_class: Some("durable-defaults".into()),
                    signature: "VIOLATION [b] lost".into(),
                    minimal: "disk=cut | run C=4".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let r = report(&doc);
        let at = |s: &str| r.find(s).unwrap_or_else(|| panic!("{s} not in {r}"));
        assert!(at("| durable-defaults |") < at("### Expected under a failing disk"));
        assert!(at("### Expected under a failing disk") < at("| corrupted-files |"));
        assert!(at("| corrupted-files |") < at("| io-errors |"));
        assert!(
            at("### durable-defaults (found as lying-disk")
                < at("## Minimal reproducers, expected under a failing disk")
        );
        assert!(
            at("## Minimal reproducers, expected under a failing disk")
                < at("### io-errors: `ERROR app stopped`")
        );
        // without a failing disk, the report is as before: one table, no heading
        let doc = Exploration {
            failures: vec![failure(
                2,
                "durable-defaults",
                "disk=cut | run C=4",
                "VIOLATION [b] lost",
            )],
            ..Default::default()
        };
        let r = report(&doc);
        assert!(!r.contains("failing disk"), "{r}");
        assert!(r.contains(
            "## Failures by class and signature\n\n| class | signature | runs | seeds | reproduced |\n|---|---|---|---|---|\n| durable-defaults |"
        ));
    }
}
