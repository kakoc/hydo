//! `hydo explain <image> "<schedule>"` and `hydo explain <run dir>` (Milestone 165,
//! docs/design/explain.md): runs a failing schedule and its neighbours (the schedule with one
//! guest token removed, with one fault moved by one step, without its disk faults, the same
//! schedule on another image with `--with-image`, or schedules given with `--with`), diffs the
//! failing run against each, and shows the diff against the passing neighbour that stays the
//! same for longest.

use crate::ctx::{abspath, die, take, Ctx};
use crate::diff;
use crate::runs::{find_image, run_to_dir, RunOpts, RUN_OPTS_HELP};
use hydo_engine::image::sha256_file;
use hydo_results::{Diff, Run};
use hydo_schedule::Schedule;
use std::path::{Path, PathBuf};

/// The guest tokens whose step a neighbour moves by one (the tokens with a step or a window).
const MOVABLE: [&str; 8] = ["K", "P", "X", "N", "O", "C", "T", "H"];

/// `tok` with its step moved by `by`: `K=redis@11+1` → `K=redis@12+1`, `C=9` → `C=10`,
/// `N=redis@3-6:delay` → `N=redis@4-7:delay`. None when the token has no step or the step would
/// go below its smallest value.
pub fn shifted(tok: &str, by: i64) -> Option<String> {
    let (k, v) = tok.split_once('=')?;
    if !MOVABLE.contains(&k) {
        return None;
    }
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).count();
    let (head, rest) = match v.find('@') {
        Some(i) => (&v[..=i], &v[i + 1..]),
        None => ("", v),
    };
    let n = digits(rest);
    if n == 0 {
        return None;
    }
    let first: i64 = rest[..n].parse().ok()?;
    let low = if k == "C" { 1 } else { 0 };
    let a = first + by;
    if a < low {
        return None;
    }
    let mut out = format!("{k}={head}{a}");
    let after = &rest[n..];
    // a window `a-b`: both ends move
    if let Some(r) = after.strip_prefix('-') {
        let m = digits(r);
        if m > 0 {
            let second: i64 = r[..m].parse().ok()?;
            out.push_str(&format!("-{}{}", second + by, &r[m..]));
            return Some(out);
        }
    }
    out.push_str(after);
    Some(out)
}

/// The neighbours of a schedule, as (how it was made, the schedule): one guest token removed,
/// one fault moved one step earlier or later, the disk faults off. Only schedules that parse and
/// differ from the given one, each once.
pub fn neighbours(sched: &str) -> Vec<(String, String)> {
    let Some((host, guest)) = sched.split_once('|') else {
        return Vec::new();
    };
    let words: Vec<&str> = guest.split_whitespace().collect();
    let (verb, toks) = match words.split_first() {
        Some((v, t)) => (*v, t.to_vec()),
        None => return Vec::new(),
    };
    let host = host.trim();
    let make = |h: &str, t: &[String]| {
        let mut s = format!("{h} | {verb}");
        for x in t {
            s.push(' ');
            s.push_str(x);
        }
        s
    };
    let toks: Vec<String> = toks.iter().map(|s| s.to_string()).collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for i in 0..toks.len() {
        let mut t = toks.clone();
        t.remove(i);
        out.push((format!("without {}", toks[i]), make(host, &t)));
    }
    for i in 0..toks.len() {
        for by in [-1, 1] {
            if let Some(n) = shifted(&toks[i], by) {
                let mut t = toks.clone();
                t[i] = n.clone();
                out.push((format!("with {} moved to {n}", toks[i]), make(host, &t)));
            }
        }
    }
    for w in host.split_whitespace() {
        if w.starts_with("disk=") && w != "disk=none" {
            let h: Vec<&str> = host
                .split_whitespace()
                .map(|x| if x == w { "disk=none" } else { x })
                .collect();
            out.push((
                format!("with disk=none instead of {w}"),
                make(&h.join(" "), &toks),
            ));
        }
    }
    let mut seen = vec![sched.trim().to_string()];
    out.retain(|(_, s)| {
        if seen.contains(s) || Schedule::parse(s).is_err() {
            return false;
        }
        seen.push(s.clone());
        true
    });
    out
}

/// The guest tokens that are faults: a neighbour of `--why` leaves out one of them. The others
/// (`W=` the composed workload, `I=` a walk, the settings such as `R=`) set what the run does.
const FAULTS: &str = "KJPNOCTQXBHFAGLU";

/// The neighbours of `hydo explain --why` without `--with`: the schedule without each of its
/// faults, and without its disk faults.
pub fn fault_neighbours(sched: &str) -> Vec<(String, String)> {
    neighbours(sched)
        .into_iter()
        .filter(|(how, _)| {
            how.starts_with("with disk=none")
                || how
                    .strip_prefix("without ")
                    .and_then(|t| t.split_once('='))
                    .is_some_and(|(k, _)| k.len() == 1 && FAULTS.contains(k))
        })
        .collect()
}

/// How far two runs go together: the conversation and the stop of the first difference (a
/// later first difference is a closer neighbour).
pub fn reach(d: &Diff) -> (usize, u64) {
    match &d.first {
        None => (usize::MAX, u64::MAX),
        Some(f) => (
            diff::CONVERSATIONS
                .iter()
                .position(|c| *c == f.conversation)
                .unwrap_or(0),
            f.a.as_ref().and_then(|p| p.stop).unwrap_or(0),
        ),
    }
}

const USAGE: &str = "usage: hydo explain [IMG] \"<schedule>\" [--image IMG] [--out DIR]
                    [--with \"<schedule>\" | <run dir>]... [--with-image IMG2] [--max N]
                    [--why [--lines N]] [--vcpus N] [--turn-margin N]
       hydo explain <run dir> [--out DIR] [...]
    runs a failing schedule (or takes a run directory's) and its neighbours: the schedule with one
    guest token removed, with one fault moved one step, without its disk faults (--max N runs the
    first N of them), the same schedule on IMG2 (--with-image) and any --with schedule; diffs the
    failing run against each (diff.json and diff.txt in each neighbour's directory) and shows the
    diff against the passing neighbour whose first difference comes latest (docs/design/explain.md).
    Every neighbour is a fresh boot of one VM, one after the other; a run already in DIR with the
    same schedule and image is reused (so an interrupted explain goes on where it stopped).
    Every run has the failing run's vCPU options (a run directory's recorded ones by default).

  --why  says in plain words why the failing run and a passing run differ: the first thing
    the system did differently (the schedule's own faults left out), where each service's log
    first differs, and every thread's stack at that moment in both runs. Give the passing run
    with --with (a schedule or a run directory). Without it, hydo runs the schedule once without
    each of its faults and takes the passing run that stays the same for longest. Each run is
    replayed to read its logs and its stacks; the recorded runs do not change. The report is
    why.txt in DIR, and \"why\" in the neighbour's diff.json.
  --lines N  with --why: shows up to N lines of each log that the other run's log never has
    (default 6). When a log has more, the first half of them come first, then the lines that
    name what the other run's own lines name (a node, a stream, a queue).

  The run options:";

/// `hydo explain`.
pub fn cmd_explain(ctx: &Ctx, argv: &[String]) -> i32 {
    let mut args = argv.to_vec();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}\n{RUN_OPTS_HELP}");
        return 0;
    }
    let out = take(&mut args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| diff::new_out_dir("explain"));
    let other = take(&mut args, "--with-image").map(|p| abspath(Path::new(&p)));
    let max: Option<usize> = take(&mut args, "--max").map(|m| {
        m.parse()
            .unwrap_or_else(|_| die(&format!("--max {m}: not a number")))
    });
    let lines: usize = take(&mut args, "--lines").map_or(crate::why::LOG_ONLY, |m| {
        m.parse()
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or_else(|| die(&format!("--lines {m}: not a number above 0")))
    });
    let given_opts = (args.iter().any(|a| a == "--vcpus" || a == "--turn-margin"))
        .then(|| RunOpts::take(ctx, &mut args));
    let why = match args.iter().position(|a| a == "--why") {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    };
    let t0 = std::time::Instant::now();
    let mut with = Vec::new();
    while let Some(w) = take(&mut args, "--with") {
        with.push(w);
    }
    let with_given = !with.is_empty();
    let _ = std::fs::create_dir_all(&out);
    // the failing run: a run directory's, or a new one
    let given_dir = args
        .first()
        .map(PathBuf::from)
        .filter(|p| p.join(hydo_results::RUN_DOC).is_file());
    let (image, sched, a_dir, opts) = match given_dir {
        Some(d) => {
            args.remove(0);
            let run: Run = hydo_results::reader::read_run(&d.join(hydo_results::RUN_DOC))
                .unwrap_or_else(|e| die(&e.to_string()));
            let image = match run.image.as_ref() {
                _ if args.iter().any(|a| a == "--image") => find_image(ctx, &mut args),
                Some(i) => abspath(Path::new(i.resolved.as_deref().unwrap_or(&i.path))),
                None => die(&format!("{}: names no image; give --image", d.display())),
            };
            // M205: the recorded run's vCPU options, unless given
            let opts = given_opts.clone().unwrap_or_else(|| {
                RunOpts::of_eargs(
                    run.engine
                        .as_ref()
                        .and_then(|e| e.args.as_deref())
                        .unwrap_or(&[]),
                )
            });
            (image, run.schedule.clone(), d, opts)
        }
        None => {
            let image = find_image(ctx, &mut args);
            if args.len() != 1 {
                eprintln!("{USAGE}");
                return 2;
            }
            let opts = given_opts
                .clone()
                .unwrap_or_else(|| RunOpts::take(ctx, &mut Vec::new()));
            (image, args[0].clone(), out.join("a"), opts)
        }
    };
    if !image.is_file() {
        die(&format!("no such image: {}", image.display()));
    }
    let sha = sha256_file(&image).ok();
    let a_done = hydo_results::reader::read_run(&a_dir.join(hydo_results::RUN_DOC))
        .is_ok_and(|r| r.schedule == sched);
    if !a_done {
        println!("hydo explain: the schedule        {sched}");
        let Some(run) = run_to_dir(ctx, &image, sha.clone(), &sched, &a_dir, &opts) else {
            die(&format!(
                "the schedule produced no RESULT line (see {})",
                a_dir.join("engine.log").display()
            ));
        };
        crate::runs::print_warnings(&run);
    }
    let a = diff::load(&a_dir).unwrap_or_else(|e| die(&e));
    println!(
        "hydo explain: A = {}   {}",
        a_dir.display(),
        a.run.verdict.text
    );
    // the neighbours: (how it was made, schedule, image); `--why` with `--with` compares with
    // the given runs only, and without it with the schedule without each fault
    let auto = if !why {
        neighbours(&sched)
    } else if with.is_empty() {
        fault_neighbours(&sched)
    } else {
        Vec::new()
    };
    let mut nbs: Vec<(String, String, PathBuf)> = auto
        .into_iter()
        .map(|(h, s)| (h, s, image.clone()))
        .collect();
    if let Some(m) = max {
        nbs.truncate(m);
    }
    // a passing run's directory given with --with (Milestone 412): compared as it is
    let mut given_runs: Vec<(usize, PathBuf)> = Vec::new();
    for w in with {
        let p = PathBuf::from(&w);
        if p.join(hydo_results::RUN_DOC).is_file() {
            let r = hydo_results::reader::read_run(&p.join(hydo_results::RUN_DOC))
                .unwrap_or_else(|e| die(&e.to_string()));
            given_runs.push((nbs.len(), abspath(&p)));
            nbs.push((
                format!("the run {}", p.display()),
                r.schedule.clone(),
                image.clone(),
            ));
        } else {
            nbs.push((format!("replaced by {w}"), w, image.clone()));
        }
    }
    if let Some(o) = &other {
        nbs.push((
            format!("schedule on the image {}", o.display()),
            sched.clone(),
            o.clone(),
        ));
    }
    let mut rows: Vec<(String, String, Diff, PathBuf)> = Vec::new();
    // the run directory of each row's neighbour, when it is not the row's own directory
    let mut run_dirs: Vec<PathBuf> = Vec::new();
    for (i, (how, s, img)) in nbs.iter().enumerate() {
        let dir = out.join(format!("n{:02}", i + 1));
        println!("hydo explain: neighbour {:>2}      {s}   ({how})", i + 1);
        if let Some((_, given)) = given_runs.iter().find(|(k, _)| *k == i) {
            let b = match diff::load(given) {
                Ok(b) => b,
                Err(e) => {
                    println!("hydo explain:   {e}");
                    continue;
                }
            };
            let mut d = diff::diff(&a, &b);
            d.neighbour = Some(how.clone());
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = diff::write(&dir, &d) {
                die(&format!("{}: {e}", dir.display()));
            }
            println!("hydo explain:   {}", b.run.verdict.text);
            rows.push((how.clone(), s.clone(), d, dir));
            run_dirs.push(given.clone());
            continue;
        }
        let isha = if img == &image {
            sha.clone()
        } else {
            sha256_file(img).ok()
        };
        // a neighbour run before in this directory (an interrupted or repeated explain) is kept
        let done = hydo_results::reader::read_run(&dir.join(hydo_results::RUN_DOC))
            .is_ok_and(|r| &r.schedule == s && r.image.and_then(|i| i.sha256) == isha);
        if !done && run_to_dir(ctx, img, isha, s, &dir, &opts).is_none() {
            println!(
                "hydo explain:   no RESULT line (see {})",
                dir.join("engine.log").display()
            );
            continue;
        }
        let b = match diff::load(&dir) {
            Ok(b) => b,
            Err(e) => {
                println!("hydo explain:   {e}");
                continue;
            }
        };
        let mut d = diff::diff(&a, &b);
        d.neighbour = Some(how.clone());
        if let Err(e) = diff::write(&dir, &d) {
            die(&format!("{}: {e}", dir.display()));
        }
        println!("hydo explain:   {}", b.run.verdict.text);
        rows.push((how.clone(), s.clone(), d, dir.clone()));
        run_dirs.push(dir);
    }
    let runs_s = t0.elapsed().as_secs_f64();
    // the table, then the closest neighbour with another verdict
    let mut text = format!(
        "hydo explain: {} neighbours of\n  {sched}\n  ({})\n\n",
        rows.len(),
        a.run.verdict.text
    );
    for (how, _, d, dir) in &rows {
        let first = d
            .first
            .as_ref()
            .map(|f| {
                format!(
                    "first difference in {} at {} ({})",
                    f.conversation,
                    f.a.as_ref()
                        .and_then(|p| p.stop)
                        .map(|s| format!("stop {s}"))
                        .unwrap_or_else(|| "the end".into()),
                    f.level
                )
            })
            .unwrap_or_else(|| {
                if d.a.fingerprints.fp == d.b.fingerprints.fp {
                    "the same run (equal fingerprints)".into()
                } else {
                    "no difference in the records, other fingerprints".into()
                }
            });
        text.push_str(&format!(
            "  {:<9} {:<44} {}   ({})\n",
            d.b.verdict.kind,
            how,
            first,
            dir.display()
        ));
        // what the checks judge differently, in one line
        if let Some(o) = &d.first_outcome {
            let what = o.details.first().cloned().unwrap_or_else(|| {
                o.lines
                    .first()
                    .map(|l| {
                        format!(
                            "{} {}",
                            if l.a.is_some() {
                                "only in A:"
                            } else {
                                "only in B:"
                            },
                            l.text
                        )
                    })
                    .unwrap_or_default()
            });
            text.push_str(&format!("            judged: {what}\n"));
        }
    }
    let mut best = rows
        .iter()
        .enumerate()
        .filter(|(_, (_, _, d, _))| d.b.verdict.kind != a.run.verdict.kind)
        .max_by_key(|(_, (_, _, d, _))| (reach(d), std::cmp::Reverse(d.hunks)));
    // `--why` with the runs given: the closest of them, also when it fails too (two forms of
    // one failure, such as a cut at +64 ms against one at +65 ms)
    if best.is_none() && why && with_given {
        best = rows
            .iter()
            .enumerate()
            .max_by_key(|(_, (_, _, d, _))| (reach(d), std::cmp::Reverse(d.hunks)));
    }
    let best_run = best.map(|(i, _)| run_dirs[i].clone());
    let best = best.map(|(_, r)| r);
    match best {
        None => text.push_str(&format!(
            "\nNo neighbour has another verdict than {}: every neighbour fails the same way (or \
             none ran). Give a passing schedule with --with, or another image with --with-image.\n",
            a.run.verdict.kind
        )),
        Some((how, s, d, dir)) => {
            let which = if d.b.verdict.kind == a.run.verdict.kind {
                "The closest given run (it fails too)"
            } else {
                "The closest neighbour with another verdict"
            };
            text.push_str(&format!(
                "\n{which}: {how}\n  {s}\n  ({})\n\n",
                dir.display()
            ));
            text.push_str(&diff::render(d));
            if why {
                let mut times = crate::why::Times::default();
                let b_run = best_run.clone().unwrap_or_else(|| dir.clone());
                match crate::why::why(ctx, &a_dir, &b_run, lines, &mut times) {
                    Ok(w) => {
                        let wt = crate::why::render(&w);
                        let mut d = d.clone();
                        d.why = Some(w);
                        if let Err(e) = diff::write(dir, &d) {
                            die(&format!("{}: {e}", dir.display()));
                        }
                        let total = t0.elapsed().as_secs_f64();
                        let timing = format!(
                            "\nIt took {total:.0} s: the runs {runs_s:.0} s, reading the logs \
                             {:.0} s, the stacks {:.0} s.\n",
                            times.logs, times.stacks
                        );
                        let _ = std::fs::write(out.join("why.txt"), format!("{wt}{timing}"));
                        text.push_str(&format!("\n{wt}{timing}"));
                    }
                    Err(e) => text.push_str(&format!("\nhydo explain --why: {e}\n")),
                }
            }
        }
    }
    print!("\n{text}");
    let _ = std::fs::write(out.join("explain.txt"), &text);
    println!(
        "hydo explain: the runs and their diffs are in {}",
        out.display()
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_moves_by_one() {
        assert_eq!(shifted("K=redis@11+1", 1).as_deref(), Some("K=redis@12+1"));
        assert_eq!(shifted("K=redis@11+1", -1).as_deref(), Some("K=redis@10+1"));
        assert_eq!(shifted("C=9", -1).as_deref(), Some("C=8"));
        assert_eq!(shifted("C=1", -1), None);
        assert_eq!(
            shifted("N=redis@3-6:delay,300ms", 1).as_deref(),
            Some("N=redis@4-7:delay,300ms")
        );
        assert_eq!(shifted("T=17:-30", 1).as_deref(), Some("T=18:-30"));
        assert_eq!(shifted("R=no", 1), None);
        assert_eq!(shifted("W=0000002a,p4", 1), None);
    }

    #[test]
    fn why_leaves_out_each_fault_and_keeps_the_workload() {
        let n = fault_neighbours(
            "disk=none dseed=0 | run K=rabbit2@1+3 P=rabbit1@16+11 W=5764a73c,p3,q2,r1000 L=rabbit3@21+3",
        );
        let how: Vec<&str> = n.iter().map(|(h, _)| h.as_str()).collect();
        assert_eq!(
            how,
            [
                "without K=rabbit2@1+3",
                "without P=rabbit1@16+11",
                "without L=rabbit3@21+3"
            ]
        );
        let r = fault_neighbours("disk=cut dseed=1f16055b6d41c6d9 | run C=9 R=no");
        let s: Vec<&str> = r.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            s,
            [
                "disk=cut dseed=1f16055b6d41c6d9 | run R=no",
                "disk=none dseed=1f16055b6d41c6d9 | run C=9 R=no",
            ]
        );
    }

    #[test]
    fn the_pinned_reproducers_neighbours() {
        let n = neighbours("disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=24");
        let s: Vec<&str> = n.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            s,
            [
                "disk=none dseed=4d5cb825dfaab05b | run C=24",
                "disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1",
                "disk=none dseed=4d5cb825dfaab05b | run K=redis@10+1 C=24",
                "disk=none dseed=4d5cb825dfaab05b | run K=redis@12+1 C=24",
                "disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=23",
                "disk=none dseed=4d5cb825dfaab05b | run K=redis@11+1 C=25",
            ]
        );
        assert_eq!(n[0].0, "without K=redis@11+1");
        let r = neighbours("disk=cut dseed=1f16055b6d41c6d9 | run C=9 R=no");
        let s: Vec<&str> = r.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            s,
            [
                "disk=cut dseed=1f16055b6d41c6d9 | run R=no",
                "disk=cut dseed=1f16055b6d41c6d9 | run C=9",
                "disk=cut dseed=1f16055b6d41c6d9 | run C=8 R=no",
                "disk=cut dseed=1f16055b6d41c6d9 | run C=10 R=no",
                "disk=none dseed=1f16055b6d41c6d9 | run C=9 R=no",
            ]
        );
    }
}
