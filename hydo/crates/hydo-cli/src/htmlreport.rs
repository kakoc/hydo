//! `hydo report --html [DIR] [-o FILE]`: one self-contained web page for a run directory
//! (`hydo run`, `hydo explain`), an exploration directory (`hydo explore`) or a CI run's output
//! directory (`hydo ci run`), made to understand a failure and to share it.
//!
//! The page shows the summary (verdict, system, engine, host CPU, hydo and its fingerprint
//! epoch, schedule), each failure with its minimal schedule and the command that replays it, the
//! failing run's timeline (the events `hydo inspect events` lists), where it first differs from a
//! passing neighbour (`hydo diff`), the property table, a CI run's state of each finding against
//! its base commit, and the versions a finding is in when the results carry them. A `hydo
//! compare-versions` directory gets a page of its own: where the two versions first part on each
//! schedule (Milestone 298).
//!
//! It is made from the directory's files only: no VM runs. The page holds its style sheet and its
//! one small script and loads nothing, so it works opened from disk and as an attachment. Its
//! size is bounded: the timeline keeps at most [`MAX_EVENTS`] events, a log at most
//! [`MAX_LOG`] bytes, and the page says what it left out and which command shows it all.

pub mod account;
mod comparepage;
pub mod history;
pub mod merged;
mod page;
mod statspage;
pub mod story;
#[cfg(test)]
mod tests;
pub mod text;

use crate::ctx::{die, pjoin, take, OUT};
use crate::diff;
use crate::inspect::drive::{Recorded, RunFiles};
use crate::inspect::timeline;
use crate::inspect::work::quote;
use hydo_explore::advice::{self, What};
use hydo_results::{
    CiFinding, CiRun, Diff, DiffLine, Divergence, Engine, Exploration, Failure, Image,
    PropertyTable, Run, Shrink, Stream, TimelineEvent,
};
use hydo_schedule::describe;
use hydo_schedule::Schedule;
use page::{
    badge, code, copy_block, cut, cut_bytes, esc, facts, md, pill, plain, table, verdict_words,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The most events one timeline keeps.
pub const MAX_EVENTS: usize = 400;
/// The longest text of one event.
const EVENT_TEXT: usize = 300;
/// The most bytes of one log or piece of evidence.
pub const MAX_LOG: usize = 4000;
/// Failures of an exploration or findings of a CI run that get a timeline and a diff.
const DETAILED: usize = 4;
/// Passing shrink candidates diffed against a minimal schedule, at most.
const CANDIDATES: usize = 8;

pub const USAGE: &str =
    "usage: hydo report --html [DIR] [-o FILE] [--against RUN_DIR] [--diff DIFF]
       hydo report --html DIR DIR... [-o FILE]
  writes one web page for a run directory, an exploration directory, a `hydo ci run` output
  directory or a `hydo compare-versions` directory: the verdict, each failure with its minimal schedule and the command that replays
  it, the failing run's timeline, where it first differs from a passing neighbour, and the
  property table. The page is one file that loads nothing, so it opens from disk and can be
  attached to an issue or kept as a CI artifact. DIR defaults to hydo-out/explore, FILE to
  DIR/report.html.
  --against RUN_DIR  the passing run to compare a run with (its first difference, as hydo diff)
  --diff DIFF        a diff.json, a hydo diff directory or a hydo explain directory to show
  An exploration compares each minimal schedule with its passing shrink candidates; a hydo
  explain directory given as DIR shows its closest passing neighbour.
  Several exploration directories of one image give one page of their problems, each once with
  every exploration and seed that showed it (FILE defaults to the first DIR's
  report-merged.html).";

/// What a directory holds.
enum Input {
    Run {
        dir: PathBuf,
        run: Box<Run>,
        /// `hydo explain`'s directory when DIR was one.
        explain: Option<PathBuf>,
    },
    Exploration {
        dir: PathBuf,
        doc: Box<Exploration>,
        events: Option<Stream>,
    },
    Ci {
        dir: PathBuf,
        doc: Box<CiRun>,
    },
    /// `hydo compare-versions`' directory (Milestone 298).
    Compare(Box<hydo_results::CompareDoc>),
    /// `hydo explore --configs` (Milestone 299).
    Configs {
        doc: Box<hydo_results::ConfigsDoc>,
    },
}

fn read_input(d: &Path) -> Result<Input, String> {
    if let Some((_, doc)) = hydo_results::compare_of(d) {
        return Ok(Input::Compare(Box::new(doc)));
    }
    if let Some(doc) = hydo_results::configs_of(d) {
        return Ok(Input::Configs { doc: Box::new(doc) });
    }
    let ci = d.join("ci-run.json");
    if ci.is_file() {
        let t = std::fs::read_to_string(&ci).map_err(|e| format!("{}: {e}", ci.display()))?;
        return match hydo_results::reader::document(&t)
            .map_err(|e| format!("{}: {e}", ci.display()))?
        {
            hydo_results::reader::Record::CiRun(r) => Ok(Input::Ci {
                dir: d.to_path_buf(),
                doc: r,
            }),
            _ => Err(format!("{}: not a CI run document", ci.display())),
        };
    }
    if d.join("explain.txt").is_file() && d.join("a").join(hydo_results::RUN_DOC).is_file() {
        let a = d.join("a");
        let run = hydo_results::reader::read_run(&a.join(hydo_results::RUN_DOC))
            .map_err(|e| e.to_string())?;
        return Ok(Input::Run {
            dir: a,
            run: Box::new(run),
            explain: Some(d.to_path_buf()),
        });
    }
    if d.join("explain.txt").is_file() {
        // `hydo explain <run dir>`: the run is where its diffs say
        if let Some(df) = best_explained(d) {
            for a in [PathBuf::from(&df.a.dir), d.join("..").join(&df.a.dir)] {
                if let Ok(run) = hydo_results::reader::read_run(&a.join(hydo_results::RUN_DOC)) {
                    return Ok(Input::Run {
                        dir: a,
                        run: Box::new(run),
                        explain: Some(d.to_path_buf()),
                    });
                }
            }
        }
        return Err(format!(
            "{}: a hydo explain directory whose failing run is not found; give the run directory and --diff {}",
            d.display(),
            d.display()
        ));
    }
    match hydo_results::read_dir(d).map_err(|e| e.to_string())? {
        hydo_results::Results::Run { run, .. } => Ok(Input::Run {
            dir: d.to_path_buf(),
            run,
            explain: None,
        }),
        hydo_results::Results::Exploration {
            doc: Some(doc),
            events,
            ..
        } => Ok(Input::Exploration {
            dir: d.to_path_buf(),
            doc,
            events,
        }),
        hydo_results::Results::Exploration { .. } => Err(format!(
            "{}: the exploration has not finished (no exploration.json yet); `hydo report {}` says how far it got",
            d.display(),
            d.display()
        )),
    }
}

/// `hydo report --html ...` (the `--html` already taken).
pub fn cmd(argv: &[String]) -> i32 {
    let mut args = argv.to_vec();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return 0;
    }
    let out = take(&mut args, "-o").or_else(|| take(&mut args, "--out"));
    let against = take(&mut args, "--against").map(PathBuf::from);
    let diff_arg = take(&mut args, "--diff").map(PathBuf::from);
    if args.iter().any(|a| a.starts_with('-')) {
        eprintln!("{USAGE}");
        return 2;
    }
    // Milestone 345: several explorations of one image, their problems as one list
    if args.len() > 1 {
        if against.is_some() || diff_arg.is_some() {
            eprintln!("hydo report --html: --against and --diff take one directory");
            return 2;
        }
        let rounds = merged::read(&args).unwrap_or_else(|e| die(&format!("no report: {e}")));
        let html = merged::page(&rounds);
        let file = out.unwrap_or_else(|| pjoin(&args[0], "report-merged.html"));
        if let Err(e) = std::fs::write(&file, &html) {
            die(&format!("{file}: {e}"));
        }
        println!(
            "hydo: wrote {file} ({} KiB): the problems of {} explorations, each once",
            html.len().div_ceil(1024),
            rounds.len()
        );
        return 0;
    }
    let d = args
        .first()
        .cloned()
        .unwrap_or_else(|| pjoin(OUT, "explore"));
    let input = read_input(Path::new(&d)).unwrap_or_else(|e| die(&format!("no report: {e}")));
    let extra = Extra {
        against,
        diff: diff_arg,
        shown_dir: d.clone(),
    };
    let html = render(&input, &extra).unwrap_or_else(|e| die(&e));
    let file = out.unwrap_or_else(|| pjoin(&d, "report.html"));
    if let Err(e) = std::fs::write(&file, &html) {
        die(&format!("{file}: {e}"));
    }
    println!(
        "hydo: wrote {file} ({} KiB): open it in a browser, or attach it to an issue or a CI run",
        html.len().div_ceil(1024)
    );
    0
}

/// The page of a `hydo ci run` output directory (`hydo ci record --report`): `shown` is the
/// directory as the user named it.
pub fn ci_dir_page(dir: &Path, shown: &str) -> Result<String, String> {
    match read_input(dir)? {
        Input::Ci { dir, doc } => Ok(ci_page(
            &dir,
            &doc,
            &Extra {
                shown_dir: shown.to_string(),
                ..Extra::default()
            },
        )),
        _ => Err(format!("{}: not a hydo ci run directory", dir.display())),
    }
}

/// What the command line adds to a directory.
#[derive(Clone, Debug, Default)]
struct Extra {
    against: Option<PathBuf>,
    diff: Option<PathBuf>,
    /// The directory as the user named it (the page shows it and the commands use it).
    shown_dir: String,
}

fn render(input: &Input, extra: &Extra) -> Result<String, String> {
    match input {
        Input::Run { dir, run, explain } => run_page(dir, run, explain.as_deref(), extra),
        Input::Exploration { dir, doc, events } => {
            Ok(exploration_page(dir, doc, events.as_ref(), extra))
        }
        Input::Ci { dir, doc } => Ok(ci_page(dir, doc, extra)),
        Input::Compare(doc) => Ok(comparepage::page(doc, &extra.shown_dir)),
        Input::Configs { doc } => Ok(configs_page(doc, extra)),
    }
}

/// The page of `hydo explore --configs` (Milestone 299): the settings, each combination with the
/// classes of failure it found, and each failure across the combinations with the values it
/// needs and whether a documented trade-off explains it.
fn configs_page(doc: &hydo_results::ConfigsDoc, extra: &Extra) -> String {
    use hydo_results::config_status as cs;
    let shown = &extra.shown_dir;
    let bugs = doc.findings.iter().filter(|f| !f.by_design).count();
    let design = doc.findings.len() - bugs;
    let title = if doc.findings.is_empty() {
        "No setting failed".to_string()
    } else {
        format!(
            "{} failure{} across the settings{}",
            doc.findings.len(),
            if doc.findings.len() == 1 { "" } else { "s" },
            if design > 0 {
                format!(", {design} of them a documented trade-off")
            } else {
                String::new()
            }
        )
    };
    let mut body = top(
        &format!(
            "hydo report · {} · hydo explore --configs",
            esc(&doc.manifest)
        ),
        &esc(&title),
        &esc(&doc.summary),
    );
    body.push_str(&h2("settings", "The settings"));
    let rows: Vec<(String, Vec<String>)> = doc
        .settings
        .iter()
        .map(|s| {
            let notes: Vec<String> = s
                .tradeoffs
                .iter()
                .map(|t| format!("{}: {}", code(&t.value), esc(&t.note)))
                .collect();
            (
                String::new(),
                vec![
                    code(&s.param),
                    esc(&s.services.join(", ")),
                    s.values
                        .iter()
                        .map(|v| code(v))
                        .collect::<Vec<_>>()
                        .join(", "),
                    if notes.is_empty() {
                        "none".into()
                    } else {
                        notes.join("<br>")
                    },
                ],
            )
        })
        .collect();
    body.push_str(&table(
        &[
            "Setting",
            "Service",
            "Values (the default first)",
            "Documented trade-off",
        ],
        &rows,
    ));
    body.push_str(&h2("combinations", "What each combination found"));
    body.push_str(&format!(
        "<p class=\"small\">Each combination is its own image, explored with the seeds {} and the options {}.</p>\n",
        esc(&doc.seeds),
        code(&doc.explore_args.join(" "))
    ));
    let rows: Vec<(String, Vec<String>)> = doc
        .combinations
        .iter()
        .map(|c| {
            let found = if c.status != cs::EXPLORED {
                format!(
                    "{} {}",
                    badge("warn", &c.status),
                    esc(c.why.as_deref().unwrap_or(""))
                )
            } else if c.classes.is_empty() {
                badge("ok", "none")
            } else {
                c.classes
                    .iter()
                    .map(|k| {
                        let label = doc
                            .findings
                            .iter()
                            .find(|f| f.key == k.key && f.class == k.class)
                            .map(|f| {
                                if f.by_design {
                                    badge("note", "documented trade-off")
                                } else {
                                    badge("bad", "failed")
                                }
                            })
                            .unwrap_or_default();
                        format!("{label} {}<br>{}", esc(&k.class), code(&k.schedule))
                    })
                    .collect::<Vec<_>>()
                    .join("<br>")
            };
            (
                String::new(),
                vec![
                    code(&c.label),
                    format!("{} of {}", c.failed, c.schedules),
                    found,
                ],
            )
        })
        .collect();
    body.push_str(&table(
        &[
            "Combination",
            "Failed schedules",
            "Failures found (minimal schedule)",
        ],
        &rows,
    ));
    if !doc.findings.is_empty() {
        body.push_str(&h2("findings", "Each failure across the combinations"));
    }
    for (n, f) in doc.findings.iter().enumerate() {
        let mut s = format!(
            "<div class=\"card\"><h3>{}. {}</h3>\n",
            n + 1,
            esc(&f.title.clone().unwrap_or_else(|| f.class.clone()))
        );
        s.push_str(&format!(
            "<p>{} {}</p>\n",
            if f.by_design {
                pill("note", "the setting's documented trade-off, not a bug")
            } else {
                pill("bad", "a failure to look at")
            },
            esc(&f.class)
        ));
        let with = if f.only_with.is_empty() {
            "It appears with every value explored.".to_string()
        } else {
            let mut by: Vec<(String, Vec<String>)> = Vec::new();
            for v in &f.only_with {
                match by.iter_mut().find(|(p, _)| p == &v.param) {
                    Some((_, vs)) => vs.push(v.value.clone()),
                    None => by.push((v.param.clone(), vec![v.value.clone()])),
                }
            }
            format!(
                "It appears only with {}, and not with {}.",
                by.iter()
                    .map(|(p, vs)| format!("{p} = {}", vs.join(" or ")))
                    .collect::<Vec<_>>()
                    .join(" and "),
                f.not_found_with.join("; ")
            )
        };
        s.push_str(&format!("<p>{}</p>\n", esc(&with)));
        if f.by_design {
            s.push_str(
                "<p>The project's documentation says these values weaken a promise:</p>\n<ul>\n",
            );
            for t in &f.tradeoffs {
                s.push_str(&format!("<li>{}: {}</li>\n", code(&t.value), esc(&t.note)));
            }
            s.push_str("</ul>\n");
        } else if !f.only_with.is_empty() {
            s.push_str("<p>No <code>tradeoff:</code> note of the manifest explains it: a bug under these values, or a trade-off the manifest does not name.</p>\n");
        }
        s.push_str("<p>The minimal schedule and its replay:</p>\n");
        s.push_str(&copy_block(&f.schedule));
        s.push_str(&copy_block(&f.replay));
        s.push_str("</div>\n");
        body.push_str(&s);
    }
    body.push_str(&h2("next", "Next"));
    body.push_str(&format!(
        "<div class=\"card\"><p>Each combination's exploration has its own report: {}</p></div>\n",
        code(&format!("hydo report {shown}/<combination>"))
    ));
    page::document(&format!("{} (hydo report)", plain(&title)), &body)
}

// ---------------------------------------------------------------- words shared by the pages

/// `1 run`, `2 runs`.
fn plural(n: u64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// The system's name, from its image's file name (`explore-ob-redis-arm64.cpio.gz`: redis).
fn system_of(image: &str) -> Option<String> {
    let base = Path::new(image).file_name()?.to_str()?;
    let mut s = base.strip_prefix("explore-ob-")?.to_string();
    for suf in [".cpio.gz", "-disk.img", ".img", "-arm64", "-agent"] {
        if let Some(x) = s.strip_suffix(suf) {
            s = x.to_string();
        }
    }
    (!s.is_empty()).then_some(s)
}

fn image_words(i: &Image) -> String {
    let base = Path::new(&i.path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| i.path.clone());
    let mut s = match system_of(&i.path) {
        Some(n) => format!("{} (image {})", esc(&n), code(&base)),
        None => format!("image {}", code(&base)),
    };
    if let Some(h) = &i.sha256 {
        s.push_str(&format!(
            " <span class=\"muted\">sha256 {}</span>",
            esc(&cut(h, 17))
        ));
    }
    s
}

fn engine_words(e: &Engine) -> String {
    let mut s = match e.backend.as_deref() {
        Some("hvm") => "the Mac engine (Apple's Hypervisor.framework)".to_string(),
        Some("kvm") => "the KVM engine (Linux KVM, no kernel module)".to_string(),
        Some("hvx") => "the hvx engine (hydo's own kernel module)".to_string(),
        Some(b) => format!("the {b} engine"),
        None => "not recorded".to_string(),
    };
    let mut more = Vec::new();
    if let Some(v) = e.vcpus {
        more.push(format!("{v} vCPU{}", if v == 1 { "" } else { "s" }));
    }
    if let Some(m) = e.ram_mib {
        more.push(format!("{m} MiB of guest RAM"));
    }
    if let Some(c) = &e.cpu {
        more.push(format!("CPU level {c}"));
    }
    if let Some(m) = &e.module_srcversion {
        more.push(format!("module {m}"));
    }
    if !more.is_empty() {
        s.push_str(&format!(", {}", more.join(", ")));
    }
    esc(&s)
}

fn host_words(e: &Engine) -> Option<String> {
    e.host_cpu
        .as_ref()
        .map(|h| esc(&format!("{} ({})", h.model, h.vendor)))
}

fn hydo_words(version: Option<&str>, epoch: Option<u64>) -> String {
    let v = version.unwrap_or("not recorded");
    match epoch {
        Some(e) => format!(
            "{} <span class=\"muted\">(fingerprint epoch {e}: fingerprints compare only between runs of one epoch)</span>",
            esc(v)
        ),
        None => esc(v),
    }
}

/// The `hydo run` command line that runs `schedule` on `image` with the engine's options.
fn run_command(image: &str, engine: Option<&Engine>, schedule: &str) -> String {
    let mut w = vec!["hydo run".to_string()];
    if let Some(e) = engine {
        if e.backend.as_deref() == Some("kvm") {
            w.push("--backend kvm".into());
        }
        let o = crate::runs::RunOpts::of_eargs(e.args.as_deref().unwrap_or(&[]));
        if let Some(n) = o.vcpus {
            w.push(format!("--vcpus {n}"));
        }
        if let Some(m) = o.turn_margin {
            w.push(format!("--turn-margin {m}"));
        }
    }
    w.push(format!("--image {}", quote(image)));
    w.push(format!("\"{schedule}\""));
    w.join(" ")
}

/// A recorded command line without the backquotes the explorer puts around it.
fn unquote(c: &str) -> String {
    c.trim().trim_matches('`').to_string()
}

/// How schedule `b` was made from schedule `a` (`without R=everysec`, `with disk=none instead
/// of disk=lying:1`).
pub fn schedule_change(a: &str, b: &str) -> String {
    let toks = |s: &str| -> Vec<String> {
        s.split_whitespace()
            .filter(|t| *t != "|")
            .map(str::to_string)
            .collect()
    };
    let (ta, tb) = (toks(a), toks(b));
    let only_a: Vec<&String> = ta.iter().filter(|t| !tb.contains(t)).collect();
    let only_b: Vec<&String> = tb.iter().filter(|t| !ta.contains(t)).collect();
    let key = |t: &str| t.split(['=', '@']).next().unwrap_or("").to_string();
    match (only_a.as_slice(), only_b.as_slice()) {
        ([], []) => "the same schedule".into(),
        ([x], [y]) if key(x) == key(y) => format!("with {y} instead of {x}"),
        (xs, []) => format!(
            "without {}",
            xs.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")
        ),
        ([], ys) => format!(
            "with {} added",
            ys.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")
        ),
        (xs, ys) => format!(
            "without {}, with {}",
            xs.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" "),
            ys.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")
        ),
    }
}

/// The top of a page: a small line naming the report, the title, and the lead paragraph (HTML).
fn top(eyebrow: &str, title: &str, lead: &str) -> String {
    page::header(eyebrow, title, lead)
}

/// A heading of the plain part.
fn h2(id: &str, title: &str) -> String {
    format!("<h2 id=\"{id}\">{}</h2>\n", esc(title))
}

/// Everything for specialists, folded at the bottom of the page.
fn share(inner: &str) -> String {
    format!(
        "<details class=\"share\" id=\"details\"><summary>Details for a bug report</summary>\n{inner}</details>\n"
    )
}

/// A heading inside the details.
fn h3(id: &str, title: &str) -> String {
    format!("<h3 id=\"{id}\">{}</h3>\n", esc(title))
}

/// One problem as in the approved mockup: its number, title, labels, how many runs show it, what
/// happens, "Is it a bug?", the command, and a link to its runs in the details (HTML).
struct Card<'a> {
    n: usize,
    problem: &'a advice::Problem,
    /// A label before the attention label (a CI finding's state against the base).
    state: Option<String>,
    /// Runs that show it, of all runs.
    runs: Option<(usize, u64)>,
    /// What happens, in one or two sentences (plain words with backquotes).
    happens: String,
    /// More HTML after it (a short list).
    more: String,
    /// The command.
    command: String,
    /// A line after the command (HTML), such as the accept command of a CI finding.
    after: String,
    /// The id of its runs in the details.
    link: Option<String>,
}

fn card(c: &Card) -> String {
    let p = c.problem;
    let mut s = format!(
        "<div class=\"card problem\" id=\"p{}\"><div class=\"num\">{}</div><div>\n<h3>{}</h3>\n<p>",
        c.n,
        c.n,
        md(&p.title)
    );
    if let Some(st) = &c.state {
        s.push_str(st);
    }
    s.push_str(&story::attention_pill(p.attention));
    if let Some((k, of)) = c.runs {
        s.push_str(&format!(
            "<span class=\"muted\">{k} of {of} run{}</span>",
            if of == 1 { "" } else { "s" }
        ));
    }
    s.push_str("</p>\n");
    if let Some((k, of)) = c.runs.filter(|(_, of)| *of > 0) {
        let pct = ((k as f64 / of as f64) * 100.0).round().clamp(1.0, 100.0);
        s.push_str(&format!(
            "<div class=\"bar {}\"><span style=\"width:{pct}%\"></span></div>\n",
            // a failing disk's bar has the colour of the expected
            match p.attention {
                advice::Attention::FailingDisk => advice::Attention::Expected.id(),
                a => a.id(),
            }
        ));
    }
    if !c.happens.is_empty() {
        s.push_str(&format!("<p>{}</p>\n", md(&c.happens)));
    }
    s.push_str(&c.more);
    s.push_str(&format!("<p><b>Is it a bug?</b> {}</p>\n", md(&p.todo)));
    s.push_str(&copy_block(&c.command));
    s.push_str(&c.after);
    if let Some(l) = &c.link {
        s.push_str(&format!(
            "<p class=\"small\"><a href=\"#{l}\">Open this failure →</a></p>\n"
        ));
    }
    s.push_str("</div></div>\n");
    s
}

/// The seeds after an exploration's range (`1-30`: `31-130`).
fn next_seeds(seeds: Option<&str>) -> String {
    let last = seeds
        .and_then(|s| s.rsplit(['-', ',']).next())
        .and_then(|x| x.trim().parse::<u64>().ok());
    match last {
        Some(b) => format!("{}-{}", b + 1, b + 100),
        None => "1-100".into(),
    }
}

/// The `hydo explore` command for more runs, from the project's folder when it has one.
fn explore_more(pr: &story::Project, image: &str, seeds: Option<&str>) -> String {
    let mut w = vec!["hydo explore".to_string()];
    // by the image's file name, as the replay lines: a merged exploration's path is a runner's
    if let Some(i) = story::image_arg(pr, Some(image)) {
        w.push(format!("--image {}", quote(&i)));
    }
    w.push(format!("--seeds {}", next_seeds(seeds)));
    w.join(" ")
}

/// The sentence under each problem's accept lines: one key per way its runs failed, and the
/// other problems that take the same key, because a key names the failing check and the
/// failure, not the cause (two causes of one lost write share it).
fn accept_notes(items: &mut [Item]) {
    let keys: Vec<Vec<String>> = items.iter().map(|it| it.accept.clone()).collect();
    for (i, it) in items.iter_mut().enumerate() {
        let mut parts = Vec::new();
        if it.accept.len() > 1 {
            parts.push("one key for each way these runs failed".to_string());
        }
        let others: Vec<String> = keys
            .iter()
            .enumerate()
            .filter(|(j, ks)| *j != i && ks.iter().any(|k| it.accept.contains(k)))
            .map(|(j, _)| (j + 1).to_string())
            .collect();
        if !others.is_empty() {
            parts.push(format!(
                "the same key as problem {}: a key names the failing check, not the cause, so \
                 accepting it accepts both",
                describe::and_list(&others)
            ));
        }
        if !parts.is_empty() {
            let mut t = parts.join("; ");
            if let Some(f) = t.get(..1) {
                t = f.to_uppercase() + &t[1..];
            }
            it.accept_note = format!("{t}. These lines are for `hydo ci run` (`hydo guide ci`).");
        } else if !it.accept.is_empty() {
            it.accept_note = "This line is for `hydo ci run` (`hydo guide ci`).".into();
        }
    }
}

/// The finding key `hydo ci accept` takes for a failing run.
fn key_of(run: &Run) -> Option<String> {
    crate::ci::key::of_verdict(&run.verdict.text, &run.findings).map(|(_, _, k)| k)
}

/// "What held": the passing runs and the runs with a working disk and safe settings, in one or
/// two sentences.
fn held_html(h: Option<&Held>) -> String {
    let Some(h) = h else {
        return "<div class=\"card\"><p>The runs that passed are not recorded.</p></div>\n".into();
    };
    format!(
        "<div class=\"card\"><p>{}{}</p></div>\n",
        pill(if h.passed > 0 { "ok" } else { "bad" }, "Passed"),
        esc(&h.words())
    )
}

/// The checks that held or were never reached, and the faults the runs never had (for the
/// details).
fn coverage_html(props: Option<&PropertyTable>) -> String {
    let Some(t) = props else {
        return String::new();
    };
    let mut s = String::new();
    let words = |p: &hydo_results::Property| -> String {
        if p.message.trim().is_empty() {
            code(&p.id)
        } else {
            format!("{} ({})", esc(p.message.trim()), code(&p.id))
        }
    };
    let own = |p: &&hydo_results::Property| !p.id.starts_with("fault.");
    let held: Vec<String> = t
        .properties
        .iter()
        .filter(own)
        .filter(|p| p.status == "ok" && p.runs_failed == 0)
        .map(words)
        .collect();
    if !held.is_empty() {
        s.push_str(&format!(
            "<p>Your checks that held in every run: {}.</p>\n",
            held.join("; ")
        ));
    }
    let never: Vec<String> = t
        .properties
        .iter()
        .filter(own)
        .filter(|p| p.status.starts_with("not-"))
        .map(words)
        .collect();
    if !never.is_empty() {
        s.push_str(&format!(
            "<p>Your checks that these runs never reached: {}.</p>\n",
            never.join("; ")
        ));
    }
    let mut untried: Vec<&str> = Vec::new();
    let mut options: Vec<&str> = Vec::new();
    for p in t
        .properties
        .iter()
        .filter(|p| p.id.starts_with("fault.") && p.status.starts_with("not-"))
    {
        if let Some((w, o)) = story::untried_words(&p.id) {
            if !untried.contains(&w) {
                untried.push(w);
            }
            if !options.contains(&o) {
                options.push(o);
            }
        }
    }
    if !untried.is_empty() {
        s.push_str(&format!(
            "<p>These runs never had {}. To try them too, add {} to <code>hydo explore</code>.</p>\n",
            esc(&describe::and_list(
                &untried.iter().map(|x| x.to_string()).collect::<Vec<_>>()
            )),
            describe::and_list(&options.iter().map(|o| code(o)).collect::<Vec<_>>())
        ));
    }
    s
}

fn footer(source: &str) -> String {
    format!(
        "<footer>Made by <code>hydo report --html</code> from {}. The page is one file and loads \
         nothing from the network. Every schedule on it replays bit for bit on the same image and \
         hydo version.</footer>\n",
        code(source)
    )
}

// ---------------------------------------------------------------- the timeline

/// A run's events: the timeline of `hydo inspect events` when the run has control transcripts,
/// else the events `hydo diff` reads from its consoles alone.
pub(crate) fn events_of(dir: &Path, run: &Run, files: &RunFiles) -> Vec<TimelineEvent> {
    if let Ok(rec) = Recorded::of(dir, run.clone(), files.clone()) {
        if !rec.transcripts.is_empty() {
            let mut evs = timeline::events(&rec);
            // the result's verdict repeats the last conversation's
            if evs
                .iter()
                .any(|e| e.kind == "verdict" && e.conversation != "result")
            {
                evs.retain(|e| !(e.kind == "verdict" && e.conversation == "result"));
            }
            return evs;
        }
    }
    let l = diff::load_run(dir, run.clone(), files);
    l.events
        .iter()
        .map(|e| TimelineEvent {
            point: e.stop.map(|s| format!("{}:{s}", e.conv)),
            conversation: e.conv.to_string(),
            stop: e.stop,
            at: e.at,
            kind: timeline::kind_of(e).to_string(),
            text: e.text.clone(),
            service: timeline::service_of(&e.text, e.json.as_ref().unwrap_or(&Value::Null)),
            details: None,
        })
        .collect()
}

/// A command hydo runs in the guest for itself: the modules and `tc` calls of a network fault
/// (the modules' `insmod` ends with status 254 on a kernel that has them built in), and the
/// rotation of a service's log. Its events are details, not the system's story.
fn hydo_own(text: &str) -> bool {
    let cmd = text.split_once("): ").map(|x| x.1).unwrap_or(text);
    let cmd = cmd.strip_prefix("run ").unwrap_or(cmd).trim_start();
    let prog = cmd.split_whitespace().next().unwrap_or("");
    let args = cmd[prog.len()..].trim_start();
    (prog.ends_with("busybox") && args.starts_with("insmod "))
        || prog == "insmod"
        || prog.ends_with("/bin/tc")
        || (cmd.contains("cat /tmp/hydo/") && cmd.contains(".log.old"))
}

/// An event's label, its colour, and whether it is a detail hidden until the reader asks.
fn kind_label(e: &TimelineEvent) -> (&'static str, &'static str, bool) {
    let t = e.text.as_str();
    match e.kind.as_str() {
        "fault" => ("fault", "bad", false),
        "exit" => ("process ended", "warn", false),
        "probe" => ("readiness check", "", false),
        "done" if hydo_own(t) => ("hydo's own command", "", true),
        "done" => ("command ended", "", false),
        "refused" => ("refused", "warn", false),
        "kernel" => ("kernel", "warn", false),
        "preempt" => ("thread switch", "note", false),
        "value" => ("recorded value", "note", true),
        "verdict" if t.contains("VIOLATION") || t.contains("ERROR") => ("verdict", "bad", false),
        "verdict" => ("verdict", "ok", false),
        "end" => ("phase ended", "", false),
        "assertion" if t.starts_with("HYDO-ASSERT-DECL") => ("assertion declared", "", true),
        "assertion" if t.contains("ok=false") || t.contains("\"ok\":false") => {
            ("assertion", "bad", false)
        }
        "assertion" => ("assertion", "ok", false),
        "report" => ("report", "", false),
        "note" if t.starts_with("hydo-ob: command:") => ("host note", "", true),
        "note" => ("host note", "", false),
        "command" if t.starts_with("spawn [") => ("service start", "note", false),
        "command" if t.starts_with("signal [") => ("signal", "warn", false),
        "command" => ("command", "", true),
        "snapshot" => ("snapshot", "", true),
        "engine" => ("engine", "", true),
        "guest" => ("guest output", "", true),
        _ => ("event", "", true),
    }
}

fn conversation_words(c: &str) -> &'static str {
    match c {
        "boot" => "Boot and setup, before the workload (the same in every run of this image)",
        "run" => "The workload, under the schedule's faults",
        "recovery" => {
            "The recovery boot: the machine starts again after the power cut, and the checks run"
        }
        "result" => "The result",
        _ => "Other events",
    }
}

/// The timeline as a table, the details hidden behind a check box (no script needed).
fn timeline_html(id: &str, evs: &[TimelineEvent], more: &str) -> String {
    let labelled: Vec<(&TimelineEvent, (&str, &str, bool))> =
        evs.iter().map(|e| (e, kind_label(e))).collect();
    let total = labelled.len();
    let minor_total = labelled.iter().filter(|(_, l)| l.2).count();
    // keep every event while they fit; else the main events first, in order
    let kept: Vec<&(&TimelineEvent, (&str, &str, bool))> = if total <= MAX_EVENTS {
        labelled.iter().collect()
    } else {
        let majors = total - minor_total;
        let mut room_minor = MAX_EVENTS.saturating_sub(majors);
        let mut room_major = MAX_EVENTS;
        labelled
            .iter()
            .filter(|(_, l)| {
                if l.2 {
                    if room_minor > 0 {
                        room_minor -= 1;
                        return true;
                    }
                    false
                } else if room_major > 0 {
                    room_major -= 1;
                    true
                } else {
                    false
                }
            })
            .collect()
    };
    let minor_kept = kept.iter().filter(|(_, l)| l.2).count();
    let mut s = String::from("<div class=\"tl\">\n");
    s.push_str(&format!(
        "<p class=\"muted\">Each row is one event, in order. <b>Stop</b> is the moment at which \
         hydo's host side looked at the guest (<code>hydo inspect start DIR --at run:STOP</code> \
         goes back there); <b>clock</b> is the engine's virtual clock, the same in every replay. \
         The main events are shown; {minor_kept} more (commands, hydo's own setup, snapshots, \
         the guest's own output) are behind the box.</p>\n"
    ));
    s.push_str(&format!(
        "<input type=\"checkbox\" class=\"all\" id=\"{id}\"> <label for=\"{id}\">Show every event</label>\n"
    ));
    s.push_str("<div class=\"scroll\"><table>\n<thead><tr><th>Stop</th><th class=\"c-clock\">Clock</th><th>What</th><th>Service</th><th>Event</th></tr></thead>\n<tbody>\n");
    let mut conv = "";
    for (e, (label, colour, minor)) in &kept {
        if e.conversation != conv {
            conv = e.conversation.as_str();
            s.push_str(&format!(
                "<tr class=\"conv\"><td colspan=\"5\">{}</td></tr>\n",
                esc(conversation_words(conv))
            ));
        }
        let class = if *minor { " class=\"minor\"" } else { "" };
        s.push_str(&format!(
            "<tr{class}><td class=\"n\">{}</td><td class=\"n c-clock\">{}</td><td><span class=\"kind {colour}\">{}</span></td><td>{}</td><td class=\"t\">{}</td></tr>\n",
            e.stop.map(|x| x.to_string()).unwrap_or_default(),
            e.at.map(|x| x.to_string()).unwrap_or_default(),
            esc(label),
            esc(e.service.as_deref().unwrap_or("")),
            esc(&cut(&e.text, EVENT_TEXT))
        ));
    }
    s.push_str("</tbody></table></div>\n");
    if kept.len() < total {
        s.push_str(&format!(
            "<p class=\"muted\">The run has {total} events; this page keeps {} of them. {more}</p>\n",
            kept.len()
        ));
    } else if !more.is_empty() {
        s.push_str(&format!("<p class=\"muted\">{more}</p>\n"));
    }
    s.push_str("</div>\n");
    s
}

/// How many keys with a change the page shows.
const MAX_VALUE_KEYS: usize = 12;

/// One key's history as a table: its stops in the run's order up to `upto` (every stop without
/// it), each changed value marked, and the stops of a break marked (Milestone 291).
fn value_table(
    k: &hydo_results::ValueKey,
    upto: Option<usize>,
    b: Option<&hydo_results::ValueBreak>,
) -> String {
    let mut s = String::new();
    let mut head = match &k.key {
        Some(key) => format!("Key {}", code(key)),
        None => "Values without a key".into(),
    };
    if !k.copies.is_empty() {
        let c: Vec<String> = k.copies.iter().map(|c| code(c)).collect();
        head.push_str(&format!(" and its copy {}", c.join(", ")));
    }
    s.push_str(&format!("<p><b>{head}</b></p>\n"));
    s.push_str("<div class=\"scroll\"><table>\n<thead><tr><th>Stop</th><th>Function</th><th>When</th><th>Called from</th>");
    for n in &k.names {
        s.push_str(&format!("<th>{}</th>", esc(n)));
    }
    s.push_str("</tr></thead>\n<tbody>\n");
    for (i, p) in k.points.iter().enumerate() {
        if upto.is_some_and(|u| i > u) {
            break;
        }
        let mut fun = esc(crate::inspect::values::short(&p.function));
        if let Some(own) = &p.key {
            fun.push_str(&format!(" {}", code(own)));
        }
        if let Some(b) = b {
            let mut marks = Vec::new();
            if b.reference == i as u64 {
                marks.push(badge("ok", "the reference"));
            }
            if b.changed == i as u64 {
                marks.push(badge("warn", "first changed here"));
            }
            if b.point == i as u64 {
                marks.push(badge("bad", "broke the property"));
            }
            if !marks.is_empty() {
                fun.push_str(&format!(" {}", marks.join(" ")));
            }
        }
        s.push_str(&format!(
            "<tr><td class=\"n\">{}</td><td>{fun}</td><td>{}</td><td>{}</td>",
            esc(p.point.as_deref().unwrap_or("")),
            esc(&p.when),
            esc(p
                .caller
                .as_deref()
                .map(crate::inspect::values::short)
                .unwrap_or(""))
        ));
        for n in &k.names {
            let v = p.values.get(n).map(String::as_str).unwrap_or("");
            match k
                .changes
                .iter()
                .find(|c| c.point == i as u64 && &c.name == n)
            {
                Some(c) => s.push_str(&format!(
                    "<td>{} <span class=\"muted\">(was {})</span></td>",
                    badge("bad", v),
                    esc(&c.from)
                )),
                None => s.push_str(&format!("<td>{}</td>", esc(v))),
            }
        }
        s.push_str("</tr>\n");
    }
    s.push_str("</tbody></table></div>\n");
    s
}

/// The value history (Milestone 285): each key whose recorded values changed, as a table of
/// its stops, the changed value marked. Since Milestone 291 it starts with each broken value
/// property (`// hydo: keep`): the first key that broke it, its history up to the break. None:
/// the run has no record plan or no recorded call.
fn values_html(dir: &Path, run: &Run, shown: &str) -> Option<String> {
    let rec = Recorded::of(dir, run.clone(), RunFiles::default()).ok()?;
    let (_, plan) = crate::inspect::values::plan_of(&rec, None).ok()?;
    let (calls, keys, props) = crate::inspect::values::judged(&rec, &plan).ok()?;
    if calls == 0 {
        return None;
    }
    let mut s = String::new();
    for p in &props {
        let first = keys.iter().find_map(|k| {
            k.breaks
                .iter()
                .find(|b| b.property == p.property)
                .map(|b| (k, b))
        });
        let Some((k, b)) = first else {
            s.push_str(&format!(
                "<p>{} The value property {} ({}) held: {} stops of {} keys were judged.</p>\n",
                badge("ok", "held"),
                code(&p.property),
                esc(&format!("{}:{}", p.file, p.line)),
                p.stops,
                p.keys
            ));
            continue;
        };
        s.push_str(&format!(
            "<p>{} The value property {} ({}) says that {}. {} of the {} keys it judged broke \
             it. The first is below, up to the stop that broke it: {} was {} there, and {} at the \
             reference.</p>\n",
            badge("bad", "broken"),
            code(&p.property),
            esc(&format!("{}:{}", p.file, p.line)),
            md(&p.words),
            p.broken,
            p.keys,
            code(&b.name),
            code(&b.value),
            code(&b.expected)
        ));
        s.push_str(&value_table(k, Some(b.point as usize), Some(b)));
    }
    let changed: Vec<&hydo_results::ValueKey> =
        keys.iter().filter(|k| !k.changes.is_empty()).collect();
    s.push_str(&format!(
        "<p>The program's <code>// hydo: record</code> lines recorded {calls} calls for {} keys. \
         {} of the keys had a value that changed between two of their stops; each such key is \
         below, with every stop of its history in the run's order. A changed value is marked. \
         <code>hydo inspect values {} --text</code> lists every key.</p>\n",
        keys.len(),
        changed.len(),
        esc(&quote(shown))
    ));
    for k in changed.iter().take(MAX_VALUE_KEYS) {
        s.push_str(&value_table(k, None, None));
    }
    if changed.len() > MAX_VALUE_KEYS {
        s.push_str(&format!(
            "<p class=\"muted\">{} more keys changed; <code>hydo inspect values {} --changes --text</code> lists them.</p>\n",
            changed.len() - MAX_VALUE_KEYS,
            esc(&quote(shown))
        ));
    }
    Some(s)
}

// ---------------------------------------------------------------- the diff

fn point_words(p: Option<&hydo_results::DiffPoint>) -> String {
    match p {
        Some(p) => match p.stop {
            Some(s) => format!("stop {s}"),
            None => "the result".into(),
        },
        None => "nowhere".into(),
    }
}

fn divergence_html(d: &Divergence, a: &str, b: &str) -> String {
    let mut s = format!(
        "<p>In the {} part of the runs, at {} in {a} and {} in {b} (level {}).</p>\n",
        esc(match d.conversation.as_str() {
            "boot" => "boot",
            "run" => "workload",
            "recovery" => "recovery boot",
            "result" => "result",
            c => c,
        }),
        esc(&point_words(d.a.as_ref())),
        esc(&point_words(d.b.as_ref())),
        esc(&d.level)
    );
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    let mut row = |class: &str, sign: &str, l: &DiffLine, p: Option<&hydo_results::DiffPoint>| {
        rows.push((
            class.to_string(),
            vec![
                esc(sign),
                format!("<span class=\"n\">{}</span>", esc(&point_words(p))),
                esc(&l.level),
                format!(
                    "<span class=\"t\">{}</span>",
                    esc(&cut(&l.text, EVENT_TEXT))
                ),
            ],
        ));
    };
    for l in &d.context {
        row("same", "both", l, l.a.as_ref());
    }
    let mut last_after: Option<&Option<String>> = None;
    for l in d.lines.iter().filter(|l| l.a.is_some()) {
        if last_after != Some(&l.after) {
            last_after = Some(&l.after);
        }
        row("del", &format!("only {a}"), l, l.a.as_ref());
    }
    for l in d.lines.iter().filter(|l| l.a.is_none()) {
        row("add", &format!("only {b}"), l, l.b.as_ref());
    }
    s.push_str(&table(&["", "Where", "Level", "Event"], &rows));
    if let Some(after) = d.lines.iter().find_map(|l| l.after.as_ref()) {
        s.push_str(&format!(
            "<p class=\"muted\">Where in the workload: after {}.</p>\n",
            code(after)
        ));
    }
    for x in &d.details {
        s.push_str(&format!("<p>What differs: {}</p>\n", code(x)));
    }
    s
}

/// The diff of a failing run (A) against a passing one (B), for people.
fn diff_html(d: &Diff, how: Option<&str>, a: &str, b: &str) -> String {
    let mut s = String::new();
    let how = how.or(d.neighbour.as_deref());
    s.push_str(&format!(
        "<p>This compares {a} with {b}, {}: {} ended with {}.</p>\n",
        match how {
            Some(h) => format!("which has the same schedule {}", esc(h)),
            None => "another run".into(),
        },
        code(&d.b.schedule),
        code(&d.b.verdict.text),
        a = esc(a),
        b = esc(b),
    ));
    if d.a.image_sha256 != d.b.image_sha256 {
        s.push_str("<p class=\"muted\">The two runs booted different images, so lines only one image's code writes are expected.</p>\n");
    }
    if d.identical {
        s.push_str("<p>The runs do not differ in anything hydo records here (the host's commands, the guest's lines, the results); the difference is in what these records leave out, such as the disk's contents.</p>\n");
        return s;
    }
    if let Some(f) = &d.first {
        s.push_str("<h4>Where they first part</h4>\n");
        s.push_str(&divergence_html(f, a, b));
    }
    match (&d.first_outcome, &d.first) {
        (Some(o), Some(f)) if o == f => s.push_str(
            "<p class=\"muted\">This is also the first difference in what the checks judge.</p>\n",
        ),
        (Some(o), _) => {
            s.push_str("<h4>The first difference in what the checks judge</h4>\n");
            s.push_str(&divergence_html(o, a, b));
        }
        (None, _) => {
            s.push_str("<p class=\"muted\">The runs do not differ in what the checks judge.</p>\n")
        }
    }
    if let Some(p) = &d.first_preempt {
        s.push_str("<h4>The first forced thread switch that differs</h4>\n");
        s.push_str(&divergence_html(p, a, b));
    }
    s.push_str(&format!(
        "<p class=\"muted\">The runs differ in {} place{} in all.</p>\n",
        d.hunks,
        if d.hunks == 1 { "" } else { "s" }
    ));
    s
}

/// The diff `--diff` names: a diff.json, a directory with one, or `hydo explain`'s directory
/// (its closest neighbour with another verdict).
fn read_diff_arg(p: &Path) -> Result<Diff, String> {
    if p.is_file() {
        return hydo_results::reader::read_diff(p).map_err(|e| e.to_string());
    }
    if p.join(hydo_results::DIFF_DOC).is_file() {
        return hydo_results::reader::read_diff(&p.join(hydo_results::DIFF_DOC))
            .map_err(|e| e.to_string());
    }
    best_explained(p).ok_or_else(|| {
        format!(
            "{}: no diff.json, and no hydo explain neighbour (n01/diff.json, ...) with another verdict",
            p.display()
        )
    })
}

/// `hydo explain`'s neighbour with another verdict whose first difference comes latest.
fn best_explained(dir: &Path) -> Option<Diff> {
    let mut ds: Vec<Diff> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(hydo_results::DIFF_DOC))
        .filter(|p| p.is_file())
        .filter_map(|p| hydo_results::reader::read_diff(&p).ok())
        .filter(|d| d.a.verdict.kind != d.b.verdict.kind)
        .collect();
    ds.sort_by(|x, y| {
        crate::explain::reach(x)
            .cmp(&crate::explain::reach(y))
            .then(y.b.dir.cmp(&x.b.dir))
    });
    ds.pop()
}

// ---------------------------------------------------------------- properties and checks

fn status_words(s: &str) -> (&'static str, &'static str) {
    match s {
        "ok" => ("ok", "held"),
        "violation" => ("bad", "failed"),
        "not-exercised" => ("warn", "never reached"),
        "not-evaluated" => ("warn", "never evaluated"),
        // a run that stopped with an error (0.3.3's readers saw `unknown ERROR ...`)
        "error" => ("bad", "stopped the run"),
        _ => ("warn", "unknown"),
    }
}

fn properties_html(t: &PropertyTable, over: &str) -> String {
    let order = |s: &str| match s {
        "violation" => 0,
        "not-exercised" | "not-evaluated" => 1,
        _ => 2,
    };
    let mut ps: Vec<&hydo_results::Property> = t.properties.iter().collect();
    ps.sort_by_key(|p| order(&p.status));
    let count = |f: &dyn Fn(&str) -> bool| ps.iter().filter(|p| f(&p.status)).count();
    let mut s = format!(
        "<p>{} properties over {over}: {} held, {} failed, {} never reached. A property that is \
         never reached was not tested by these schedules: the fault or the state it needs did not \
         happen.</p>\n",
        ps.len(),
        count(&|s| s == "ok"),
        count(&|s| s == "violation"),
        count(&|s| s.starts_with("not-")),
    );
    let rows: Vec<(String, Vec<String>)> = ps
        .iter()
        .map(|p| {
            let (c, w) = status_words(&p.status);
            let mut msg = esc(&p.message);
            if let Some(f) = &p.first_failure {
                msg.push_str(&format!(
                    "<br><span class=\"muted\">first failure:</span> <span class=\"t\">{}</span>",
                    esc(&cut(f, EVENT_TEXT))
                ));
            }
            (
                String::new(),
                vec![
                    badge(c, w),
                    format!("<span class=\"t\">{}</span>", esc(&p.id)),
                    esc(&p.assertion),
                    format!("{} / {}", p.runs_passed, p.runs_failed),
                    msg,
                ],
            )
        })
        .collect();
    s.push_str(&table(
        &[
            "Result",
            "Property",
            "Kind",
            "Runs held / failed",
            "What it says",
        ],
        &rows,
    ));
    s
}

/// Which error paths ran (Milestone 306, docs/design/error-paths.md): the places only runs with
/// faults reached, the places the workload reaches by itself, and the places never reached, by
/// function.
fn paths_html(c: &hydo_results::PathCoverage, shown: &str) -> String {
    use hydo_contracts::paths::{kind_words, short_function};
    let ran: Vec<&hydo_results::PathPlaceCoverage> =
        c.places.iter().filter(|p| p.runs > 0).collect();
    let mut s = format!(
        "<p>{} of {} error-handling places of the program ran in {} ({} without a fault). A \
         place is the first instruction of an error branch: the body of an <code>if err != \
         nil</code>, an <code>Err</code> given back, a <code>?</code>, an <code>unwrap</code> \
         or a panic, or a retry, recovery or rollback function. A place that never ran was not \
         tested by these schedules.</p>\n",
        ran.len(),
        c.places.len(),
        plural(c.runs, "run"),
        c.runs_without_faults
    );
    let row = |p: &hydo_results::PathPlaceCoverage| -> (String, Vec<String>) {
        let first = p
            .first
            .as_ref()
            .map(|f| {
                format!(
                    "{}<br><span class=\"muted\">{}</span>",
                    code(&f.schedule),
                    esc(&f.tag)
                )
            })
            .unwrap_or_default();
        (
            String::new(),
            vec![
                format!("<span class=\"t\">{}:{}</span>", esc(&p.file), p.line),
                format!(
                    "<span class=\"t\">{}</span>",
                    esc(short_function(&p.function))
                ),
                esc(&kind_words(&p.kind).replace('`', "")),
                format!("{}", p.runs),
                first,
            ],
        )
    };
    let only: Vec<(String, Vec<String>)> = ran
        .iter()
        .filter(|p| p.runs_without_faults == 0)
        .map(|p| row(p))
        .collect();
    let also: Vec<(String, Vec<String>)> = ran
        .iter()
        .filter(|p| p.runs_without_faults > 0)
        .map(|p| row(p))
        .collect();
    let head = ["Place", "Function", "What", "Runs", "First run (replay it)"];
    s.push_str(&format!(
        "<p><b>Ran only with faults ({})</b>: no run without a fault reached them.</p>\n",
        only.len()
    ));
    if !only.is_empty() {
        s.push_str(&table(&head, &only));
    }
    s.push_str(&format!(
        "<p><b>Ran also without faults ({})</b>: the workload reaches them by itself.</p>\n",
        also.len()
    ));
    if !also.is_empty() {
        s.push_str(&table(&head, &also));
    }
    let mut by_fn: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in c.places.iter().filter(|p| p.runs == 0) {
        by_fn
            .entry(short_function(&p.function).to_string())
            .or_default()
            .push(format!("{}:{}", p.file, p.line));
    }
    let never: usize = by_fn.values().map(Vec::len).sum();
    s.push_str(&format!(
        "<p><b>Never reached ({never} in {} functions)</b>, by function:</p>\n",
        by_fn.len()
    ));
    let rows: Vec<(String, Vec<String>)> = by_fn
        .iter()
        .map(|(f, ls)| {
            (
                String::new(),
                vec![
                    format!("<span class=\"t\">{}</span>", esc(f)),
                    format!("{}", ls.len()),
                    format!("<span class=\"t\">{}</span>", esc(&ls.join(", "))),
                ],
            )
        })
        .collect();
    if !rows.is_empty() {
        s.push_str(&table(&["Function", "Places", "Where"], &rows));
    }
    s.push_str(&format!(
        "<p class=\"small\"><code>hydo report --paths {}</code> prints the same lists.</p>\n",
        esc(&quote(shown))
    ));
    s
}

/// A run's own checks (invariants, history checks, assertions, messaging claims).
fn checks_html(run: &Run) -> String {
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    for f in &run.findings {
        let (c, w) = status_words(&f.status);
        rows.push((
            String::new(),
            vec![
                badge(c, w),
                format!("<span class=\"t\">{}</span>", esc(&f.id)),
                esc(&f.kind),
                format!(
                    "<span class=\"t\">{}</span>",
                    esc(&cut(&f.message, EVENT_TEXT))
                ),
            ],
        ));
    }
    for m in &run.messages {
        for c in &m.claims {
            let (cl, w) = status_words(&c.status);
            rows.push((
                String::new(),
                vec![
                    badge(cl, w),
                    format!("<span class=\"t\">{}</span>", esc(&c.id)),
                    "messages".into(),
                    esc(&c.summary),
                ],
            ));
        }
    }
    if rows.is_empty() {
        return String::new();
    }
    table(&["Result", "Check", "Kind", "What it found"], &rows)
}

// ---------------------------------------------------------------- versions

/// `hydo versions`' answer for this directory (Milestone 221): `versions.json` next to the
/// results document, or in its `versions/` folder, where `hydo versions <dir>` writes it
/// (`hydo_results::versions_of`).
fn versions_raw(dir: &Path, _doc_file: &str) -> Option<hydo_results::VersionsDoc> {
    hydo_results::versions_of(dir).map(|(_, d)| d)
}

fn versions_html(doc: &hydo_results::VersionsDoc) -> String {
    let mut s = format!(
        "<p>The finding's minimal schedule replayed on versions of the system, oldest first \
         (<code>hydo versions</code>, on the {} engine). One replay per version is enough: hydo \
         replays exactly, so each verdict is exact for that engine and image.</p>\n",
        esc(doc.engine.backend.as_deref().unwrap_or("recorded"))
    );
    for v in &doc.findings {
        s.push_str("<div class=\"card\">\n");
        s.push_str(&format!(
            "<h3>{}</h3>\n",
            code(v.title.as_deref().unwrap_or(&v.schedule))
        ));
        s.push_str(&format!("<p>{}</p>\n", esc(&v.summary)));
        let mut rows: Vec<(String, String)> = Vec::new();
        let mut fact = |k: &str, x: &Option<String>| {
            if let Some(x) = x {
                rows.push((k.to_string(), esc(x)));
            }
        };
        fact("Introduced in", &v.first_bad);
        fact("The last version without it", &v.last_good);
        fact("Fixed in", &v.fixed_in);
        let newest = v.versions.last().map(|r| r.version.clone());
        fact(
            "Still present in the newest version",
            &v.still_present_in_newest.map(|p| {
                format!(
                    "{} ({})",
                    if p { "yes" } else { "no" },
                    newest.clone().unwrap_or_default()
                )
            }),
        );
        fact("Contradiction", &v.contradiction);
        rows.push(("Schedule".into(), code(&v.schedule)));
        if let Some(k) = &v.key {
            rows.push(("Finding key".into(), code(k)));
        }
        rows.push(("Versions from".into(), esc(&v.source)));
        rows.push((
            "Replays".into(),
            esc(&format!("{} for {} versions", v.replays, v.versions.len())),
        ));
        s.push_str(&facts(&rows));
        let rows: Vec<(String, Vec<String>)> = v
            .versions
            .iter()
            .map(|r| {
                let word = match r.outcome.as_str() {
                    hydo_results::version_outcome::REPRODUCED => badge("bad", "reproduced"),
                    hydo_results::version_outcome::PASSES => badge("ok", "passes"),
                    hydo_results::version_outcome::FAILS_OTHERWISE => {
                        badge("warn", "fails otherwise")
                    }
                    hydo_results::version_outcome::CANNOT_RUN => badge("warn", "cannot run"),
                    other => esc(&other.replace('-', " ")),
                };
                let how = match (r.recorded, r.replay) {
                    (Some(true), _) => "the finding's own run".to_string(),
                    (_, Some(n)) => format!("replay {n}"),
                    _ => String::new(),
                };
                (
                    String::new(),
                    vec![
                        esc(&r.version),
                        word,
                        r.fingerprint.as_deref().map(code).unwrap_or_default(),
                        esc(&how),
                        esc(&cut(
                            r.verdict.as_deref().or(r.why.as_deref()).unwrap_or(""),
                            200,
                        )),
                    ],
                )
            })
            .collect();
        s.push_str(&table(
            &["Version", "Outcome", "Fingerprint", "From", "Verdict"],
            &rows,
        ));
        s.push_str("</div>\n");
    }
    s
}

// ---------------------------------------------------------------- a run

/// The most screenshots a page shows, and the largest one it embeds.
const MAX_SCREENS: usize = 12;
const MAX_SCREEN_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) fn base64(b: &[u8]) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for (k, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if k <= c.len() {
                B64[(n >> shift) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

/// A screenshot of the run directory as an `<img>` the page carries itself (None: missing or too
/// large).
fn screen_img(path: &Path, alt: &str) -> Option<String> {
    let len = std::fs::metadata(path).ok()?.len();
    if len > MAX_SCREEN_BYTES {
        return None;
    }
    let b = std::fs::read(path).ok()?;
    Some(format!(
        "<img alt=\"{}\" src=\"data:image/png;base64,{}\" style=\"display:block;max-width:100%;height:auto;border:1px solid var(--line);border-radius:6px;margin:6px 0\">\n",
        esc(alt),
        base64(&b)
    ))
}

/// The pages' screenshots of a `browser:` run (Milestone 254): `screens/` of the run directory,
/// with its `index.jsonl`. A screenshot that a failing check names comes first, under that check;
/// a screenshot that differs from its reference has the changed pixels in red beside it.
fn screens_html(dir: &Path, run: &Run) -> String {
    let sd = dir.join("screens");
    let Ok(index) = std::fs::read_to_string(sd.join("index.jsonl")) else {
        return String::new();
    };
    let entries: Vec<Value> = index
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    let field = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut shown: Vec<(Vec<String>, Value)> = entries
        .iter()
        .filter(|e| {
            let f = field(e, "file");
            f.ends_with(".png") && !f.ends_with(".diff.png")
        })
        .map(|e| {
            let f = field(e, "file");
            let named: Vec<String> = run
                .findings
                .iter()
                // the check's sentence is in its details (`details.out`), or in the message
                .filter(|x| {
                    x.status != "ok"
                        && (x.message.contains(&f)
                            || serde_json::to_string(&x.details)
                                .unwrap_or_default()
                                .contains(&f))
                })
                .map(|x| x.id.clone())
                .collect();
            (named, e.clone())
        })
        .collect();
    if shown.is_empty() {
        return String::new();
    }
    // the screenshots a finding names first, in the run's order otherwise
    shown.sort_by_key(|(named, _)| named.is_empty());
    let total = shown.len();
    let mut s = format!(
        "<p>hydo took {} of the pages in the guest; they are in {} of the run folder.</p>\n",
        plural(total as u64, "screenshot"),
        code("screens/")
    );
    for (named, e) in shown.into_iter().take(MAX_SCREENS) {
        let f = field(&e, "file");
        let test = field(&e, "test");
        let mut head = format!("<p><b>{}</b>", esc(&test));
        if !field(&e, "url").is_empty() {
            head.push_str(&format!(", the page {}", code(&field(&e, "url"))));
        }
        head.push_str(&format!(
            " <span class=\"muted\">({}; {})</span>",
            esc(&field(&e, "why")),
            code(&format!("screens/{f}"))
        ));
        if !named.is_empty() {
            let ids: Vec<String> = named.iter().map(|i| code(i)).collect();
            head.push_str(&format!(
                "<br>{} {}",
                badge("bad", "named by"),
                ids.join(", ")
            ));
        }
        head.push_str("</p>\n");
        let mut card = head;
        match screen_img(
            &sd.join(&f),
            &format!("{test}: the page at the end of the test"),
        ) {
            Some(img) => card.push_str(&img),
            None => card.push_str("<p class=\"muted\">Too large to show here.</p>\n"),
        }
        let d = f.trim_end_matches(".png").to_string() + ".diff.png";
        if let Some(img) = screen_img(&sd.join(&d), &format!("{test}: the changed pixels")) {
            card.push_str(&format!(
                "<p>The pixels that differ from the reference are red here ({}):</p>\n{img}",
                code(&format!("screens/{d}"))
            ));
        }
        s.push_str(&format!("<div class=\"card\">{card}</div>\n"));
    }
    if total > MAX_SCREENS {
        s.push_str(&format!(
            "<p class=\"muted\">{} more in {}.</p>\n",
            total - MAX_SCREENS,
            code("screens/")
        ));
    }
    s
}

/// The largest video of a walk the page embeds.
const MAX_VIDEO_BYTES: u64 = 8 * 1024 * 1024;

/// The most frames of a filmstrip a page embeds, and their bytes in all (Milestone 334).
const MAX_FRAMES: usize = 600;
const MAX_FILM_BYTES: u64 = 8 * 1024 * 1024;

/// The filmstrip of a walk (Milestone 334): `screens/film.jsonl` of a run folder (`sd`), one
/// line per action of the run itself with a small screenshot of the page after it, as a
/// timeline by step. The step that a failing check names, and every action after which the
/// watcher saw an error, a failed request or an error element, are marked. The frames of the
/// read-back check (`step: null`) come last. Empty without a filmstrip.
pub fn film_html(sd: &Path, named: &str, folder: &str) -> String {
    let Ok(text) = std::fs::read_to_string(sd.join("film.jsonl")) else {
        return String::new();
    };
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    // the steps in the order the run took them; the read-back check last
    let mut steps: Vec<Option<i64>> = Vec::new();
    for l in &lines {
        let s = l.get("step").and_then(Value::as_i64);
        if !steps.contains(&s) {
            steps.push(s);
        }
    }
    steps.sort_by_key(|s| s.map_or(i64::MAX, |x| x));
    let actions = lines
        .iter()
        .filter(|l| l.get("step").is_some_and(Value::is_i64))
        .count();
    let mut s = format!(
        "<p>Every action of this run, in order, with a small screenshot of the page after it. hydo took them in the run itself, not in a second run, so they show the run that the verdict judged. The files are {} and {}.</p>\n",
        code(&format!("{folder}film.jsonl")),
        code(&format!("{folder}film-*.jpg"))
    );
    if actions == 0 {
        s.clear();
    }
    let mut shown = 0usize;
    let mut bytes = 0u64;
    let mut cut = false;
    for st in steps {
        let of: Vec<&Value> = lines
            .iter()
            .filter(|l| l.get("step").and_then(Value::as_i64) == st)
            .collect();
        let head = match st {
            Some(n) => {
                let mark = if named.contains(&format!("walk step {n}")) {
                    format!(" {}", badge("bad", "named by the finding"))
                } else {
                    String::new()
                };
                format!("<h3>Step {n}{mark}</h3>\n")
            }
            None => "<h3>The read-back check: the pages after the run</h3>\n".to_string(),
        };
        s.push_str(&head);
        s.push_str("<div style=\"display:flex;flex-wrap:wrap;gap:10px;margin:6px 0 14px\">\n");
        for l in of {
            let field = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let k = match l.get("k") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(x)) => x.clone(),
                _ => String::new(),
            };
            let at = match st {
                Some(n) if k.chars().all(|c| c.is_ascii_digit()) => format!("{n}.{k}"),
                Some(n) if k == "start" => format!("{n}, the page opens:"),
                Some(n) => format!("{n}, {k}"),
                None => k.clone(),
            };
            let notes: Vec<String> = l
                .get("notes")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let failed = l.get("failed").and_then(Value::as_bool).unwrap_or(false);
            let bad = failed || !notes.is_empty();
            let border = if bad { "var(--bad)" } else { "var(--line)" };
            let mut fig = format!(
                "<figure style=\"width:240px;margin:0;font-size:13px\"><figcaption><b>{}</b> {}</figcaption>\n",
                esc(&at),
                esc(&field("what"))
            );
            let file = field("file");
            let p = sd.join(&file);
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if !file.is_empty() && len > 0 && shown < MAX_FRAMES && bytes + len <= MAX_FILM_BYTES {
                if let Ok(b) = std::fs::read(&p) {
                    shown += 1;
                    bytes += len;
                    fig.push_str(&format!(
                        "<img alt=\"{}\" src=\"data:image/jpeg;base64,{}\" style=\"display:block;width:240px;height:auto;border:2px solid {border};border-radius:6px;margin:4px 0\">\n",
                        esc(&format!("the page after {at}")),
                        base64(&b)
                    ));
                }
            } else if !file.is_empty() {
                cut = true;
            }
            if !field("url").is_empty() {
                fig.push_str(&format!(
                    "<span class=\"muted\">{}</span>\n",
                    esc(&field("url"))
                ));
            }
            for n in notes.iter().take(4) {
                fig.push_str(&format!("<br><span class=\"m-bad\">{}</span>\n", esc(n)));
            }
            fig.push_str("</figure>\n");
            s.push_str(&fig);
        }
        s.push_str("</div>\n");
    }
    if cut {
        s.push_str(&format!(
            "<p class=\"muted\">Some frames are not shown here, to keep the page small; they are in {}.</p>\n",
            code(folder)
        ));
    }
    s
}

/// The walk of `browser.explore` (Milestone 258), from `screens/` of the run directory: the walk
/// as a Playwright test (`repro.spec.ts`), and with `I=...,rec` a video and a trace of each step.
fn walk_html(dir: &Path) -> String {
    let sd = dir.join("screens");
    let mut s = String::new();
    let mut names: Vec<String> = std::fs::read_dir(&sd)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for f in names.iter().filter(|f| f.ends_with(".webm")) {
        let p = sd.join(f);
        let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(u64::MAX);
        s.push_str(&format!(
            "<p><b>{}</b></p>\n",
            code(&format!("screens/{f}"))
        ));
        match std::fs::read(&p) {
            Ok(b) if len <= MAX_VIDEO_BYTES => s.push_str(&format!(
                "<video controls muted style=\"display:block;max-width:100%;border:1px solid var(--line);border-radius:6px;margin:6px 0\" src=\"data:video/webm;base64,{}\"></video>\n",
                base64(&b)
            )),
            _ => s.push_str("<p class=\"muted\">Too large to show here; open the file.</p>\n"),
        }
    }
    let traces: Vec<&String> = names.iter().filter(|f| f.ends_with(".trace.zip")).collect();
    if !traces.is_empty() {
        let cmds: Vec<String> = traces
            .iter()
            .map(|f| code(&format!("npx playwright show-trace screens/{f}")))
            .collect();
        s.push_str(&format!(
            "<p>Step through each part of the walk, with the page's DOM and its requests at every action: {}</p>\n",
            cmds.join(", ")
        ));
    }
    if let Ok(t) = std::fs::read_to_string(sd.join("repro.spec.ts")) {
        let lines: Vec<&str> = t.lines().collect();
        let shown: String = lines
            .iter()
            .take(300)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        s.push_str(&format!(
            "<p>The walk as a Playwright test that runs without hydo against your own instance ({}). Faults on the page's own requests are <code>page.route</code> handlers; a fault of the backend is a comment at the step where hydo injected it.</p>\n<details><summary>{}</summary>\n<pre>{}</pre>\n</details>\n",
            code("screens/repro.spec.ts"),
            esc(&format!("repro.spec.ts, {} lines", lines.len())),
            esc(&shown)
        ));
    }
    s
}

fn diagnosis_html(run: &Run) -> String {
    let Some(d) = &run.diagnosis else {
        return String::new();
    };
    let mut s = format!("<p><b>Why it failed:</b> {}</p>\n", esc(&d.summary));
    if !d.likely.is_empty() {
        s.push_str("<ul>\n");
        for l in &d.likely {
            s.push_str(&format!("<li>{}</li>\n", esc(l)));
        }
        s.push_str("</ul>\n");
    }
    for ev in d.evidence.iter().take(6) {
        let (t, was_cut) = cut_bytes(&ev.text, MAX_LOG);
        s.push_str(&format!(
            "<details><summary>{} <span class=\"muted\">({})</span></summary>\n<pre>{}</pre>\n{}</details>\n",
            esc(&ev.what),
            esc(&ev.source),
            esc(&t),
            if was_cut || ev.truncated {
                format!(
                    "<p class=\"muted\">Cut to {MAX_LOG} bytes here; <code>hydo inspect diagnose DIR --evidence</code> shows it whole.</p>\n"
                )
            } else {
                String::new()
            }
        ));
    }
    if !d.next.is_empty() {
        s.push_str("<p>What to do next:</p>\n<ul>\n");
        for n in &d.next {
            s.push_str(&format!("<li>{}</li>\n", code(n)));
        }
        s.push_str("</ul>\n");
    }
    s
}

fn run_page(
    dir: &Path,
    run: &Run,
    explain: Option<&Path>,
    extra: &Extra,
) -> Result<String, String> {
    let shown = if explain.is_some() {
        dir.display().to_string()
    } else {
        extra.shown_dir.clone()
    };
    let evs = events_of(dir, run, &RunFiles::default());
    let notes: Vec<&str> = evs.iter().map(|e| e.text.as_str()).collect();
    let image = run.image.as_ref().map(|i| i.path.as_str());
    let pr = story::project(dir, image, &notes);
    let what = story::what_of(run, &pr);
    let class = story::class_of(run, &pr);
    let sched = Schedule::parse(&run.schedule).ok();
    let failed = run.verdict.kind != "ok";
    // the diff: --against, --diff, an explain directory, or none
    let mut how: Option<String> = None;
    let d: Option<Diff> = if let Some(b) = &extra.against {
        let a = diff::load(dir)?;
        let bl = diff::load(b)?;
        how = Some(schedule_change(&run.schedule, &bl.run.schedule));
        Some(diff::diff(&a, &bl))
    } else if let Some(p) = &extra.diff {
        Some(read_diff_arg(p)?)
    } else {
        explain.and_then(best_explained)
    };
    let problem = advice::problem(&class, &what, &pr.system, sched.as_ref(), &pr.knobs);
    let title = if failed {
        problem.title.clone()
    } else {
        format!("{} passed every check in this run", pr.system)
    };
    // Milestone 567 (tentative number): a failure's account first, the plain story below it
    let account = account::of_run(dir, run, &shown);
    let mut body = top(
        &format!(
            "hydo report · {}one run",
            if pr.named {
                format!("project <b>{}</b> · ", esc(&pr.label))
            } else {
                String::new()
            }
        ),
        &md(&title),
        &if account.is_some() {
            String::new()
        } else {
            story::lead_of(run, &evs, &what, &pr)
        },
    );
    // the verdict in one line
    let (pc, pw) = story::verdict_pill(run, &what);
    let detail = match &what {
        What::Check {
            id: Some(id),
            description: Some(desc),
            ..
        } if failed => format!("{}: {}", code(id), esc(desc)),
        What::Check { id: Some(id), .. } if failed => code(id),
        _ => String::new(),
    };
    body.push_str(&format!(
        "<div class=\"verdictline\">{}<span class=\"muted\">{detail}</span></div>\n",
        pill(pc, pw)
    ));
    if let Some(a) = &account {
        body.push_str(&account::html(a));
    }
    // when it happens
    body.push_str(&h2("when", "When it happens"));
    body.push_str(&story::steps_html(
        &run.schedule,
        &pr,
        Some(story::outcome_line(
            run,
            &what,
            evs.iter().any(|e| e.conversation == "recovery"),
        )),
    ));
    // is this a bug?
    if failed {
        body.push_str(&h2("bug", "Is this a bug?"));
        let mut s = format!(
            "<div class=\"card\"><p>{}</p>\n<p>{}</p>\n",
            story::attention_pill(problem.attention),
            md(&problem.why)
        );
        if let Some(d) = &d {
            s.push_str(&neighbour_words(&run.schedule, d, &pr));
        }
        s.push_str(&format!(
            "<p><b>What to do:</b> {}</p></div>\n",
            md(&problem.todo)
        ));
        body.push_str(&s);
    }
    // what hydo saw
    body.push_str(&h2("saw", "What hydo saw"));
    body.push_str(&story::evidence_html(run, &evs, &what, &pr));
    // browser: (Milestone 254): what the pages showed, next to the finding that names them
    let shots = screens_html(dir, run);
    if !shots.is_empty() {
        body.push_str(&h2("screens", "What the pages showed"));
        body.push_str(&shots);
    }
    // browser.explore (Milestone 334): the walk of this run, action by action
    let named: String = run
        .findings
        .iter()
        .filter(|x| x.status != "ok")
        .map(|x| {
            format!(
                "{} {}",
                x.message,
                serde_json::to_string(&x.details).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
        + &run.verdict.text;
    let film = film_html(&dir.join("screens"), &named, "screens/");
    if !film.is_empty() {
        body.push_str(&h2("film", "The walk, action by action"));
        body.push_str(&film);
    }
    // browser.explore (Milestone 258): the walk itself, as a video, a trace and a test
    let walk = walk_html(dir);
    if !walk.is_empty() {
        body.push_str(&h2("walk", "The walk"));
        body.push_str(&walk);
    }
    // see it again
    body.push_str(&h2("again", "See it again"));
    let again = story::see_again(&pr, image, run.engine.as_ref(), &run.schedule);
    body.push_str(&if failed {
        again
    } else {
        story::of_a_pass(&again)
    });
    if failed {
        let folder = pr.results_rel.clone().unwrap_or_else(|| shown.clone());
        body.push_str(&format!(
            "<p class=\"small\">To look inside the machine at the moment it failed: {}</p>\n",
            code(&format!("hydo inspect start {} --at end", quote(&folder)))
        ));
    }
    // details
    let mut s = String::new();
    let mut f: Vec<(String, String)> = vec![
        ("Verdict".into(), code(&run.verdict.text)),
        ("Schedule".into(), copy_block(&run.schedule)),
        ("Finding class".into(), code(&class)),
        (
            "Fingerprint".into(),
            format!(
                "{} <span class=\"muted\">(a hash of the machine's whole final state: a replay gives the same one)</span>",
                code(&run.fingerprints.fp)
            ),
        ),
    ];
    if let Some(i) = &run.image {
        f.push(("Image".into(), image_words(i)));
    }
    if let Some(e) = &run.engine {
        f.push(("Engine".into(), engine_words(e)));
        if let Some(h) = host_words(e) {
            f.push(("Host CPU".into(), h));
        }
    }
    f.push((
        "hydo".into(),
        hydo_words(run.hydo_version.as_deref(), run.epoch),
    ));
    if let Some(sec) = run.secs {
        f.push(("Wall time".into(), esc(&format!("{sec} s"))));
    }
    f.push(("Run folder".into(), code(&shown)));
    f.push((
        "Replay the recorded run".into(),
        copy_block(&format!("hydo repro {}", quote(&shown))),
    ));
    if let Some(i) = &run.image {
        f.push((
            "Run its schedule with the image's path".into(),
            copy_block(&run_command(&i.path, run.engine.as_ref(), &run.schedule)),
        ));
    }
    s.push_str(&format!("<div class=\"card\">{}</div>\n", facts(&f)));
    if failed {
        let mut x = String::new();
        let bad: Vec<&hydo_results::Finding> =
            run.findings.iter().filter(|x| x.status != "ok").collect();
        if !bad.is_empty() {
            x.push_str("<ul>\n");
            for b in &bad {
                x.push_str(&format!(
                    "<li>{} {} <span class=\"muted\">({})</span>: {}</li>\n",
                    badge("bad", status_words(&b.status).1),
                    code(&b.id),
                    esc(&b.kind),
                    esc(&cut(&b.message, EVENT_TEXT))
                ));
            }
            x.push_str("</ul>\n");
        }
        x.push_str(&diagnosis_html(run));
        for w in &run.warnings {
            x.push_str(&format!("<p class=\"muted\">Warning: {}</p>\n", esc(w)));
        }
        s.push_str(&h3("failure", "The failure"));
        s.push_str(&x);
    }
    let more = format!(
        "<code>hydo inspect events {}</code> lists every event with its details.",
        esc(&quote(&shown))
    );
    s.push_str(&h3("timeline", "Timeline of the run"));
    s.push_str(&timeline_html("tl-run", &evs, &more));
    if let Some(v) = values_html(dir, run, &shown) {
        s.push_str(&h3("values", "How the recorded values changed"));
        s.push_str(&v);
    }
    if run.paths.is_some() {
        if let Ok(c) = crate::delegated::paths_of_dir(dir) {
            s.push_str(&h3("paths", "Which error paths ran"));
            s.push_str(&paths_html(&c, &shown));
        }
    }
    if let Some(d) = &d {
        s.push_str(&h3("diff", "Against a passing run"));
        s.push_str(&diff_html(
            d,
            how.as_deref(),
            "the failing run",
            "the passing run",
        ));
    }
    let mut c = checks_html(run);
    if let Some(t) = &run.properties {
        c.push_str(&properties_html(t, "this run"));
    }
    if c.is_empty() {
        c = "<p>The run reported no checks.</p>\n".into();
    }
    s.push_str(&h3("checks", "Checks and properties"));
    s.push_str(&c);
    if let Some(v) = &versions_raw(dir, hydo_results::RUN_DOC) {
        s.push_str(&h3("versions", "Versions"));
        s.push_str(&versions_html(v));
    }
    s.push_str(&footer(&pjoin(&shown, hydo_results::RUN_DOC)));
    body.push_str(&share(&s));
    Ok(page::document(
        &format!("{} (hydo report)", plain(&title)),
        &body,
    ))
}

/// What a passing neighbour shows, in words: "A second run with Redis appendfsync set to
/// `always` instead of `everysec` passed every check."
fn neighbour_words(a: &str, d: &Diff, pr: &story::Project) -> String {
    let change = describe::change(a, &d.b.schedule, &pr.knobs);
    let end = if d.b.verdict.kind == "ok" {
        "passed every check".to_string()
    } else {
        format!("ended with {}", code(&d.b.verdict.text))
    };
    match change {
        Some(c) if c.contains(',') => format!("<p>A second run {}, {end}.</p>\n", md(&c)),
        Some(c) => format!("<p>A second run {} {end}.</p>\n", md(&c)),
        None => String::new(),
    }
}

// ---------------------------------------------------------------- an exploration

/// The runs of an exploration's stream by tag.
fn runs_by_tag(events: Option<&Stream>) -> BTreeMap<String, &Run> {
    let mut m = BTreeMap::new();
    if let Some(ev) = events {
        for r in ev.runs() {
            if let Some(t) = &r.tag {
                m.entry(t.clone()).or_insert(r);
            }
        }
    }
    m
}

/// The minimal schedule's confirmation run against its passing shrink candidates: the one whose
/// first difference comes latest, with how its schedule was made.
fn shrink_neighbour(
    dir: &Path,
    sh: &Shrink,
    events: Option<&Stream>,
    by_tag: &BTreeMap<String, &Run>,
) -> Option<(Diff, String, String, String)> {
    let min_tag = sh.confirmations.first()?.tag.clone()?;
    let min_run = by_tag.get(&min_tag)?;
    let mut cands: Vec<&Run> = events?
        .runs()
        .filter(|r| r.role.as_deref() == Some(hydo_results::role::SHRINK))
        .filter(|r| r.shrink.as_ref().is_some_and(|s| s.of == sh.signature))
        .filter(|r| r.verdict.kind == "ok" && r.schedule != sh.minimal)
        .filter(|r| {
            r.artifacts
                .as_ref()
                .and_then(|a| a.consoles.first())
                .is_some_and(|c| dir.join(c).is_file())
        })
        .collect();
    cands.sort_by_key(|r| std::cmp::Reverse(r.shrink.as_ref().map(|s| s.round).unwrap_or(0)));
    let mut seen: Vec<&str> = Vec::new();
    cands.retain(|r| {
        if seen.contains(&r.schedule.as_str()) {
            return false;
        }
        seen.push(&r.schedule);
        true
    });
    let a = diff::load_run(dir, (*min_run).clone(), &RunFiles::explorer(&min_tag));
    let mut best: Option<(Diff, String, String, String)> = None;
    for c in cands.into_iter().take(CANDIDATES) {
        let tag = c.tag.clone().unwrap_or_default();
        let b = diff::load_run(dir, c.clone(), &RunFiles::explorer(&tag));
        let d = diff::diff(&a, &b);
        let better = match &best {
            None => true,
            Some((bd, ..)) => crate::explain::reach(&d) > crate::explain::reach(bd),
        };
        if better {
            let how = schedule_change(&sh.minimal, &c.schedule);
            best = Some((d, how, min_tag.clone(), tag));
        }
    }
    best
}

/// What a finding class says, in words (hydo-explore's `finding_class`), for the failure whose
/// schedule is `schedule`. Milestone 301: the class `test-failed` says only that no disk fault,
/// damaged file or relaxed setting was in the run, so a schedule with other faults does not read
/// "with no fault that explains it" (0.4.0's trial, under a title with an outside service's fault).
fn class_words(c: &str, schedule: &str) -> Option<&'static str> {
    if c == "test-failed" {
        let faults = hydo_schedule::describe::describe_text(schedule, &[])
            .iter()
            .any(|x| x.part == hydo_schedule::describe::Part::Fault);
        return Some(if faults {
            "The test program failed while the faults of its schedule ran. No disk fault, damaged \
             file or relaxed setting was among them, so the faults under \"When it happens\" or \
             the timing they make are what to look at."
        } else {
            "The test program failed, with no fault in its schedule."
        });
    }
    Some(match c {
        "lying-disk" => "The disk lost writes it had reported as written (disk=lying). A system is only as safe as its disk, so this class is often expected.",
        "io-errors" => "The disk returned errors (disk=ioerr).",
        "damaged-disk" => "The disk failed as real disks can: a torn write, a misdirected write, bad sectors or a request without an answer (torn=, mis=, lse=, hang=, G=...:bad and G=...:rot).",
        "corrupted-files" => "A service's files were corrupted on purpose (G=): the system's own checks of its data are under test.",
        "upgrade" => "A service was switched to another version of itself during the run (U=), as in a rolling upgrade or a rollback.",
        "unsafe-knob" => "A setting that trades safety for speed (a setting of the project's manifest, such as R=everysec) met a power cut or lost writes.",
        "durable-defaults" => "The system failed with its safe settings and a working disk, in a run with a power cut: the most serious class.",
        "refused" => "The engine cannot run this schedule, so it is not a failure of the system.",
        "not-run" => "The host ran out of memory for this schedule's VM, so the run did not finish; it is not a failure of the system.",
        "no-fault" => "The system failed with its safe settings and a working disk, in a run without a fault.",
        // Milestone 559 (tentative number): lockstep slots alone (`--strategy races`)
        "timing" if schedule.contains(":slot,") => "The system failed with its safe settings and a working disk, in a run without a fault: concurrent requests met in lockstep slots (slot,<ms>ms), so this is a race between requests that arrive at the same moment (hydo guide races).",
        // Milestone 328: the fault families of a run without a power cut (process, network,
        // clock, protocol, timing, buggify, joined by +)
        c if advice::safe_settings(c) => "The system failed with its safe settings and a working disk, under the fault families the class names: process (kills, pauses, freezes), network, clock (clock steps), protocol (an outside service's faults), timing (the guest's tick and vCPU timing) or buggify.",
        _ => return None,
    })
}

fn class_of(f: &Failure) -> String {
    f.run.class.clone().unwrap_or_default()
}

/// One problem of an exploration: the groups of failures (class and signature) that mean the
/// same thing for a reader.
struct Prob<'a> {
    problem: advice::Problem,
    groups: Vec<usize>,
    failures: Vec<&'a Failure>,
    /// The schedule that shows it: the minimal one, else the first failure's.
    schedule: String,
    /// The minimal schedule's verdict, when hydo shrank it.
    min_verdict: Option<String>,
    /// What a passing neighbour of its minimal schedule shows (HTML).
    neighbour: Option<String>,
    /// The finding keys of its groups, one per signature.
    keys: Vec<String>,
    /// A service that did not start again: one problem per class and service, whatever the
    /// verdict's words (`ERROR redis restart failed`, `ERROR restart after the faults (redis)`).
    service: Option<(String, Option<String>)>,
}

/// One problem as the page and the terminal show it (Milestone 230: `hydo report` prints the same
/// problems as the page).
#[derive(Clone)]
pub struct Item {
    pub problem: advice::Problem,
    /// Runs that show it, of all runs.
    pub runs: Option<(usize, u64)>,
    /// What happens, in one or two sentences (plain words with backquotes): the error-line
    /// problem's; a failure's steps say it.
    pub happens: String,
    /// "When it happens": the steps of the schedule that shows it, the outcome last (plain words
    /// with backquotes).
    pub steps: Vec<String>,
    /// Why the steps are a whole failing run's (hydo did not shorten it), when they are.
    pub whole_run: Option<&'static str>,
    /// "What hydo saw" in that run: the failing service's end and its last log lines, or the
    /// error.
    pub seen: Vec<story::Seen>,
    /// The error lines of the new kinds: service, line and runs (at most 5).
    pub lines: Vec<(String, String, u64)>,
    /// New kinds beyond those 5.
    pub more_lines: usize,
    /// The command that shows it again.
    pub command: String,
    /// The schedule it shows: the minimal one when hydo shrank it, else the failing run's.
    pub schedule: String,
    /// The run of the exploration that ran that schedule: the minimal schedule's first
    /// confirmation, else the failing run (its files are in `consoles/`).
    pub tag: Option<String>,
    /// The run directory that `run_command` makes, `<exploration>/runs/seed-<n>` by the seed the
    /// failure came from (Milestone 324: an exploration keeps no run directory of its own).
    pub run_dir: Option<String>,
    /// `hydo run` with the image, the engine and `--out` of `run_dir`, for `hydo inspect`.
    pub run_command: Option<String>,
    /// The finding keys `hydo ci accept` takes for it, one per signature, each under the first
    /// problem it covers.
    pub accept: Vec<String>,
    /// A sentence under the accept lines: why there are several keys, and which other problem
    /// takes the same key (a key names the failing check, not the cause; 0.3.4's docs review).
    pub accept_note: String,
    /// The run whose failing service's log the explorer reads by a replay: the run this problem
    /// shows, when it stopped with an error.
    pub replay: Option<String>,
    /// The id of its runs in the page's details.
    pub link: String,
    /// The recording replay of its minimal schedule, for a walk through the pages.
    pub recording: Option<Recording>,
    /// The seeds of its failing first runs (Milestone 387: `hydo shrink --problem N` shrinks
    /// those that wait for their shrink).
    pub seeds: Vec<i64>,
    /// Its shrink has not ended (Milestone 387: the explorer reports before it shrinks), so it
    /// shows its failing run.
    pub not_shrunk_yet: bool,
    /// The failure's account (Milestone 567, tentative number), from the run of `tag`.
    pub account: Option<account::Account>,
}

/// The recording replay of a walk's minimal schedule (Milestone 258: `replays/rec-<k>/` of the
/// exploration's folder, with a video, a trace and `repro.spec.ts` in its `screens/`). Recording
/// slows the browser, so the replay is a run of its own: Milestone 301 shows each problem's
/// folder, and says so when that run did not fail as the minimal schedule does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    /// The folder, from the exploration's: `replays/rec-1`.
    pub dir: String,
    /// The recorded run ended with the minimal schedule's failure (its signature).
    pub same: bool,
    /// The recorded run's verdict line.
    pub verdict: String,
    /// The files of its `screens/`: the videos, the traces and the test, in name order.
    pub files: Vec<String>,
}

/// The recording replay of the minimal schedule `minimal` (None: none was made, or its run left
/// no result).
fn recording_of(dir: &Path, doc: &Exploration, minimal: &str) -> Option<Recording> {
    let (i, _, folder) = crate::delegated::recordings(doc)
        .into_iter()
        .find(|(i, ..)| doc.shrinks[*i].minimal == minimal)?;
    let rd = dir.join(REPLAYS).join(&folder);
    let run = hydo_results::reader::read_run(&rd.join(hydo_results::RUN_DOC)).ok()?;
    let want = &doc.shrinks[i].verdict;
    let same = run.verdict.text == *want
        || hydo_explore::results::signature(&run.verdict.text)
            == hydo_explore::results::signature(want);
    let mut files: Vec<String> = std::fs::read_dir(rd.join("screens"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|f| {
                    f.ends_with(".webm") || f.ends_with(".trace.zip") || f.ends_with(".spec.ts")
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    Some(Recording {
        dir: format!("{REPLAYS}/{folder}"),
        same,
        verdict: run
            .verdict
            .text
            .trim_start_matches("HYDO-ORACLE: ")
            .to_string(),
        files,
    })
}

impl Recording {
    /// What the recording shows, in plain words (backquotes for paths and commands).
    pub fn words(&self, shown: &str) -> String {
        let at = if shown.is_empty() || shown == "." {
            self.dir.clone()
        } else {
            format!("{}/{}", shown.trim_end_matches('/'), self.dir)
        };
        if self.same {
            format!(
                "A recording of this failure, with a video, a Playwright trace and the walk as a \
                 Playwright test, is in `{at}/screens/`. `hydo report --html {at}` shows the video."
            )
        } else {
            format!(
                "The recording in `{at}/screens/` does not show this failure: with recording on, \
                 the same walk ended `{}`. Recording a video slows the browser, so the recorded \
                 run has timing of its own, and a failure that depends on the walk's timing can \
                 pass in it. The command above shows the failure; the video shows the walk's \
                 actions only.",
                self.verdict
            )
        }
    }
}

/// The folder of an exploration's replays: `replays/<tag>/` is a fresh run of run `tag`'s
/// schedule, as `hydo run` makes it, with its diagnosis and the failing service's log (`hydo
/// explore` makes one for a problem whose run stopped with an error, Milestone 247:
/// [`crate::delegated::explore_replays`]).
pub const REPLAYS: &str = "replays";

/// The diagnosis of the replay of an exploration's run `tag`, when the replay ended with the same
/// failure (`verdict`, numbers aside).
fn diagnosis_of(dir: &Path, tag: &str, verdict: &str) -> Option<hydo_results::Diagnosis> {
    let run =
        hydo_results::reader::read_run(&dir.join(REPLAYS).join(tag).join(hydo_results::RUN_DOC))
            .ok()?;
    let same =
        hydo_explore::report::sig_key(&run.verdict.text) == hydo_explore::report::sig_key(verdict);
    if same {
        run.diagnosis
    } else {
        None
    }
}

/// What an exploration's page and `hydo report` say, before either is written.
pub struct ExStory<'a> {
    pub pr: story::Project,
    pub total: u64,
    /// "hydo found 3 problems in your Redis setup".
    pub title: String,
    /// The lead paragraph (plain words).
    pub lead: String,
    /// The fault kinds of the runs, in words.
    pub kinds: Vec<&'static str>,
    /// The problems, the most attention first.
    pub items: Vec<Item>,
    /// The problems made of failing runs (the error-line problem is not one).
    pub failure_problems: usize,
    /// What held: the runs that passed, and the runs with a working disk and safe settings.
    pub held: Option<Held>,
    /// `hydo explore` with the next seeds.
    pub explore_more: String,
    groups: Vec<((String, String), Vec<&'a Failure>)>,
    /// The problem (from 1) each group of failures is shown as.
    problem_of: Vec<usize>,
    new_kinds: Vec<&'a hydo_results::ErrorKind>,
    /// The runs of the event stream by tag.
    pub(crate) by_tag: BTreeMap<String, &'a Run>,
    /// The known findings of `hydo explore --known-findings` (Milestone 400), each with its
    /// failing runs: no problem of [`ExStory::items`], since none was re-run or shrunk.
    pub known: Vec<(&'a hydo_results::KnownFinding, Vec<&'a Failure>)>,
}

/// "What held" in numbers.
pub struct Held {
    pub passed: usize,
    pub total: u64,
    /// The runs with a working disk and safe settings when none of them failed (and some other
    /// run did), with their fault kinds.
    pub durable: Option<(usize, Vec<&'static str>)>,
}

impl Held {
    /// The sentences of "What held" (plain words).
    pub fn words(&self) -> String {
        let mut s = format!("{} of {} runs passed every check.", self.passed, self.total);
        if let Some((n, kinds)) = &self.durable {
            s.push_str(&format!(
                " With a working disk and your safe settings, none of the {n} runs failed{}.",
                if kinds.is_empty() {
                    String::new()
                } else {
                    format!(
                        ", {} included",
                        describe::and_list(
                            &kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>()
                        )
                    )
                }
            ));
        }
        s
    }
}

/// "What held" from the first runs (None when they are not recorded).
fn held_of(pr: &story::Project, first: &[&Run], total: u64) -> Option<Held> {
    if first.is_empty() {
        return None;
    }
    let passed = first.iter().filter(|r| r.verdict.kind == "ok").count();
    let durable: Vec<&&Run> = first
        .iter()
        .filter(|r| advice::safe_settings(&story::class_of(r, pr)))
        .collect();
    let bad = durable.iter().filter(|r| r.verdict.kind != "ok").count();
    let durable = (!durable.is_empty() && bad == 0 && passed < first.len()).then(|| {
        (
            durable.len(),
            story::fault_kinds(durable.iter().map(|r| r.schedule.as_str()), pr),
        )
    });
    Some(Held {
        passed,
        total,
        durable,
    })
}

/// The story of an exploration: its problems, what held, and what to run next.
pub fn exploration_story<'a>(
    dir: &Path,
    doc: &'a Exploration,
    events: Option<&'a Stream>,
    shown: &str,
) -> ExStory<'a> {
    let by_tag = runs_by_tag(events);
    let s_ = &doc.summary;
    let pr = story::project(dir, Some(&doc.image.path), &[]);
    let first: Vec<&Run> = events
        .map(|e| {
            e.runs()
                .filter(|r| {
                    r.role
                        .as_deref()
                        .is_none_or(|x| x == hydo_results::role::FIRST)
                })
                .collect()
        })
        .unwrap_or_default();
    // failures grouped by class and signature, in the order of their first seed
    let mut groups: Vec<((String, String), Vec<&Failure>)> = Vec::new();
    // Milestone 400: a known finding's failures are listed apart, as known
    let mut known: Vec<(&hydo_results::KnownFinding, Vec<&Failure>)> = Vec::new();
    for f in &doc.failures {
        if let Some(kf) = &f.known {
            match known.iter_mut().find(|(x, _)| x.key == kf.key) {
                Some((_, v)) => v.push(f),
                None => known.push((kf, vec![f])),
            }
            continue;
        }
        let k = (
            advice::shrink_group(&class_of(f)).to_string(),
            f.signature.clone(),
        );
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, v)) => v.push(f),
            None => groups.push((k, vec![f])),
        }
    }
    // a minimal schedule's group first
    groups.sort_by_key(|((c, sig), _)| {
        !doc.shrinks
            .iter()
            .any(|x| advice::shrink_group(&x.class) == c.as_str() && &x.signature == sig)
    });
    // the groups as problems: groups that read the same for a reader are one problem
    let mut probs: Vec<Prob> = Vec::new();
    for (gi, ((c, sig), fs)) in groups.iter().enumerate() {
        let sh = doc
            .shrinks
            .iter()
            .find(|x| advice::shrink_group(&x.class) == c.as_str() && &x.signature == sig);
        let schedule = sh
            .map(|x| x.minimal.clone())
            .unwrap_or_else(|| fs[0].run.schedule.clone());
        // the class of the schedule the problem shows: a minimal schedule that needs fewer
        // faults than the run it came from has its own (a failure found with a faulty disk whose
        // minimal schedule has a working disk is not the disk's)
        let class = match sh
            .and_then(|x| x.min_class.clone())
            .filter(|m| !m.is_empty())
        {
            Some(m) => m,
            None if c.is_empty() => story::class_of(&fs[0].run, &pr),
            None => class_of(fs[0]),
        };
        let what = story::what_of(&fs[0].run, &pr);
        let p = advice::problem(
            &class,
            &what,
            &pr.system,
            Schedule::parse(&schedule).ok().as_ref(),
            &pr.knobs,
        );
        let neighbour = sh.and_then(|sh| {
            shrink_neighbour(dir, sh, events, &by_tag).and_then(|(d, ..)| {
                let w = neighbour_words(&sh.minimal, &d, &pr);
                (!w.is_empty()).then_some(w)
            })
        });
        let service = match &what {
            What::NoRestart { service } => Some((class.clone(), service.clone())),
            _ => None,
        };
        let key = key_of(&fs[0].run);
        match probs.iter_mut().find(|x| {
            (service.is_some() && x.service == service)
                || (x.problem.title == p.title && x.problem.attention == p.attention)
        }) {
            Some(x) => {
                x.groups.push(gi);
                x.failures.extend(fs.iter().copied());
                if x.neighbour.is_none() {
                    x.neighbour = neighbour;
                }
                if let Some(k) = key.filter(|k| !x.keys.contains(k)) {
                    x.keys.push(k);
                }
            }
            None => probs.push(Prob {
                keys: key.into_iter().collect(),
                problem: p,
                groups: vec![gi],
                failures: fs.clone(),
                schedule,
                min_verdict: sh.and_then(|x| x.min_verdict.clone()),
                neighbour,
                service,
            }),
        }
    }
    // a title names the minimal schedule's setting; when the problem's runs had several relaxed
    // values of it, name them all (0.3.4's docs review: "set to `no`" over runs with `no` and
    // `everysec`)
    for x in probs.iter_mut() {
        let mut vals: Vec<String> = Vec::new();
        for f in &x.failures {
            if let Some((_, v)) = Schedule::parse(&f.run.schedule)
                .ok()
                .and_then(|sc| advice::relaxed(&sc, &pr.knobs))
            {
                if !vals.contains(&v) {
                    vals.push(v);
                }
            }
        }
        if vals.len() > 1 {
            if let Some(i) = x.problem.title.find(" set to `") {
                let rest = &x.problem.title[i + " set to `".len()..];
                if let Some(j) = rest.find('`') {
                    let quoted: Vec<String> = vals.iter().map(|v| format!("`{v}`")).collect();
                    x.problem.title = format!(
                        "{} set to {}{}",
                        &x.problem.title[..i],
                        describe::and_list(&quoted).replace(" and ", " or "),
                        &rest[j + 1..]
                    );
                }
            }
        }
    }
    // the most attention first, then the most runs
    let mut order: Vec<usize> = (0..probs.len()).collect();
    order.sort_by_key(|&i| {
        (
            probs[i].problem.attention,
            std::cmp::Reverse(probs[i].failures.len()),
            i,
        )
    });
    let new_kinds: Vec<&hydo_results::ErrorKind> = doc
        .error_kinds
        .as_ref()
        .map(|k| k.kinds.iter().filter(|x| x.new).collect())
        .unwrap_or_default();
    // Milestone 531 (tentative number): the error kinds new only in runs with a failing disk are
    // a problem of their own, after the problems with a working disk
    let kind_classes = error_kind_classes(events);
    let (disk_kinds, honest_kinds): (Vec<&hydo_results::ErrorKind>, Vec<&hydo_results::ErrorKind>) =
        new_kinds.iter().partition(|k| {
            kind_classes
                .get(&k.signature)
                .is_some_and(|c| advice::only_failing_disk(&c.iter().collect::<Vec<_>>()))
        });
    // the problems with a working disk, and those only with a failing disk, with their runs
    let disk_prob = |p: &Prob| p.problem.attention == advice::Attention::FailingDisk;
    let n_disk =
        probs.iter().filter(|p| disk_prob(p)).count() + usize::from(!disk_kinds.is_empty());
    let n_honest =
        probs.iter().filter(|p| !disk_prob(p)).count() + usize::from(!honest_kinds.is_empty());
    let n_problems = n_honest + n_disk;
    let disk_runs: usize = probs
        .iter()
        .filter(|p| disk_prob(p))
        .map(|p| p.failures.len())
        .sum();
    let honest_runs: usize = probs
        .iter()
        .filter(|p| !disk_prob(p))
        .map(|p| p.failures.len())
        .sum();
    let total = s_.schedules;
    // the top
    let setup = if pr.named {
        format!("your {} setup", pr.system)
    } else {
        "your system".to_string()
    };
    let title = match (n_problems, n_honest, n_disk) {
        (0, ..) if !known.is_empty() => {
            format!("hydo found only known findings in {total} runs of {setup}")
        }
        (0, ..) => format!("hydo found no problem in {total} runs of {setup}"),
        (1, _, 0) => format!("hydo found 1 problem in {setup}"),
        (n, _, 0) => format!("hydo found {n} problems in {setup}"),
        // Milestone 531 (tentative number): the problems of a failing disk apart
        (1, 0, _) => format!("hydo found 1 problem in {setup}, only with a failing disk"),
        (n, 0, _) => format!("hydo found {n} problems in {setup}, each only with a failing disk"),
        (_, h, d) => format!(
            "hydo found {h} problem{} in {setup}, and {d} more only with a failing disk",
            if h == 1 { "" } else { "s" }
        ),
    };
    let kinds = if first.is_empty() {
        story::fault_kinds(doc.failures.iter().map(|f| f.run.schedule.as_str()), &pr)
    } else {
        story::fault_kinds(first.iter().map(|r| r.schedule.as_str()), &pr)
    };
    let mut lead = format!(
        "hydo ran your system {total} time{} with different faults{}.",
        if total == 1 { "" } else { "s" },
        if kinds.is_empty() {
            String::new()
        } else {
            format!(
                ": {}",
                describe::and_list(&kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>())
            )
        }
    );
    if s_.failures == 0 {
        lead.push_str(" Every run passed your checks.");
    } else {
        // the title counts the problems, and each one its runs
        lead.push_str(&format!(
            " {} run{} failed.",
            s_.failures,
            if s_.failures == 1 { "" } else { "s" },
        ));
        // Milestone 531 (tentative number): how many of them had a failing disk
        if disk_runs > 0 && honest_runs == 0 {
            lead.push_str(&format!(
                " {} had a failing disk, which most systems do not survive.",
                if disk_runs == 1 { "It" } else { "Each of them" }
            ));
        } else if disk_runs > 0 {
            lead.push_str(&format!(
                " {disk_runs} of them had a failing disk, which most systems do not survive: \
                 their problems come last."
            ));
        }
        let r = text::replay_sentence(doc, "the details at the bottom");
        if !r.is_empty() {
            lead.push(' ');
            lead.push_str(&r);
        }
    }
    if !new_kinds.is_empty() {
        lead.push_str(
            " Your services also wrote error lines that your list of known errors does not have.",
        );
    }
    // the problems
    let mut items: Vec<Item> = Vec::new();
    for &i in &order {
        let x = &probs[i];
        // a command hydo did not shrink repeats a whole failing run (0.3.3, a reader of the
        // quickstart asked why): the one with the fewest faults. A group's key is the shrink's
        // class group (Milestone 328), as above: comparing the shrink's own class here made a
        // problem of the class `process` show its whole failing run beside its minimal schedule's
        // steps (the trial of Milestone 359, Milestone 360).
        let shrunk = x.groups.iter().any(|&gi| {
            let ((c, sig), _) = &groups[gi];
            doc.shrinks
                .iter()
                .any(|s| advice::shrink_group(&s.class) == c.as_str() && &s.signature == sig)
        });
        let first = if shrunk {
            x.failures[0]
        } else {
            x.failures
                .iter()
                .copied()
                .min_by_key(|f| story::fault_count(&f.run.schedule, &pr))
                .unwrap_or(x.failures[0])
        };
        let schedule = if shrunk {
            x.schedule.clone()
        } else {
            first.run.schedule.clone()
        };
        let command =
            story::replay_command(&pr, Some(&doc.image.path), Some(&doc.engine), &schedule);
        // when it happens: the steps of the schedule that shows it, and the outcome of its run
        let what = match &x.min_verdict {
            Some(v) => advice::what_of(v, &first.run.findings),
            None => story::what_of(&first.run, &pr),
        };
        let power_cut =
            story::fault_kinds(std::iter::once(schedule.as_str()), &pr).contains(&"power cuts");
        // the title says that a service did not start again
        let outcome = (!matches!(what, What::NoRestart { .. }))
            .then(|| story::outcome_line(&first.run, &what, power_cut));
        let steps = story::short_steps(&schedule, &pr, outcome);
        let error = first.run.verdict.kind == "error";
        // Milestone 387: a problem whose shrink has not ended shows its failing run
        let not_shrunk_yet = !shrunk
            && x.failures
                .iter()
                .any(|f| hydo_results::shrink_state::is_open(f.shrink_state.as_deref()));
        let whole_run = (!shrunk).then_some(if not_shrunk_yet {
            "the whole failing run, not shrunk yet"
        } else {
            "the whole failing run"
        });
        // what hydo saw: the failing service's end with its last log lines, or the error
        let tag = first.run.tag.as_deref();
        let log = tag
            .and_then(|t| diagnosis_of(dir, t, &first.run.verdict.text))
            .as_ref()
            .and_then(story::log_tail);
        let mut seen: Vec<story::Seen> = Vec::new();
        match &what {
            What::NoRestart { service: Some(svc) } => {
                let ended = tag.and_then(|t| {
                    let run = by_tag.get(t)?;
                    let evs = events_of(dir, run, &RunFiles::explorer(t));
                    story::exit_story(&evs, svc, schedule.contains("disk=ioerr"))
                });
                // the title says that it did not start again; this says how it ended
                if let Some(w) = ended {
                    seen.push(story::Seen {
                        mark: "✘",
                        class: "m-bad",
                        words: w.trim_end_matches('.').to_string(),
                        ..Default::default()
                    });
                }
            }
            What::Error { text } => seen.push(story::Seen {
                mark: "✘",
                class: "m-bad",
                words: format!("The run stopped with `{text}`"),
                ..Default::default()
            }),
            _ => {}
        }
        if let Some((svc, lines)) = log {
            // under the service's own line when there is one
            match seen.last_mut() {
                Some(l) if l.words.starts_with(&format!("`{svc}`")) => {
                    l.words.push_str(". Its log ends");
                    l.note = Some("from a replay".into());
                    l.quote = lines;
                }
                _ => seen.push(story::log_seen(&svc, lines, "from a replay")),
            }
        }
        let accept = x.keys.clone();
        let mut problem = x.problem.clone();
        if !accept.is_empty() {
            problem.todo = problem.decide.clone();
        }
        // a run directory for `hydo inspect` (Milestone 324): the schedule run once more into
        // `runs/seed-<n>` of the exploration's folder, by the seed the failure came from
        let min = shrunk
            .then(|| doc.shrinks.iter().find(|s| s.minimal == schedule))
            .flatten();
        let seed = match min {
            Some(s) => Some(s.from_seed),
            None => first.run.seed,
        };
        let shown_tag = min
            .and_then(|s| s.confirmations.first())
            .and_then(|c| c.tag.clone())
            .filter(|t| by_tag.contains_key(t))
            .or_else(|| first.run.tag.clone());
        let run_dir = seed.map(|n| format!("{}/runs/seed-{n}", shown.trim_end_matches('/')));
        // Milestone 567 (tentative number): the account of the run that shows it, with how
        // often it failed, how hydo replayed it and how it shortened it
        let mut sure_words = format!("{} of the {total} runs failed this way.", x.failures.len());
        match min {
            Some(m) => {
                sure_words.push_str(&format!(
                    " hydo shortened the failing run to the command above in {} tries{}.",
                    m.tries,
                    match (m.confirmations.len(), m.identical) {
                        (n, true) if n > 1 => format!(
                            ", then ran it {n} more times and got the same run each time, bit for bit"
                        ),
                        (n, false) if n > 1 => format!(
                            ", then ran it {n} more times, and the runs differed: look at the \
                             details before you trust one run"
                        ),
                        _ => String::new(),
                    }
                ));
            }
            None => {
                let r = text::replay_sentence(doc, "the details");
                if !r.is_empty() {
                    sure_words.push(' ');
                    sure_words.push_str(&r);
                }
            }
        }
        let account = shown_tag.as_deref().and_then(|t| {
            let run = by_tag.get(t)?;
            account::build(
                dir,
                run,
                shown,
                account::Context {
                    files: RunFiles::explorer(t),
                    project: Some(&pr),
                    sure: Some(sure_words.clone()),
                    again: Some(command.clone()),
                    look: Some(None),
                    // Milestone 570 (tentative number): `hydo explore --contrast`'s runs
                    contrasts: crate::contrast::Contrasts::read(
                        &dir.join(crate::contrast::EXPLORE_DIR).join(t),
                    ),
                },
            )
        });
        let run_command = run_dir
            .as_ref()
            .map(|d| story::run_dir_command(&doc.image.path, &doc.engine, &schedule, d));
        items.push(Item {
            problem,
            runs: Some((x.failures.len(), total)),
            happens: String::new(),
            steps,
            whole_run,
            seen,
            lines: Vec::new(),
            more_lines: 0,
            command,
            schedule: schedule.clone(),
            tag: shown_tag,
            run_dir,
            run_command,
            accept,
            accept_note: String::new(),
            replay: if error { first.run.tag.clone() } else { None },
            link: format!("f{}", x.groups[0] + 1),
            recording: if shrunk {
                recording_of(dir, doc, &x.schedule)
            } else {
                None
            },
            seeds: x.failures.iter().filter_map(|f| f.run.seed).collect(),
            not_shrunk_yet,
            account,
        });
    }
    let mut error_items: Vec<Item> = Vec::new();
    for (kinds, disk) in [(&honest_kinds, false), (&disk_kinds, true)] {
        if kinds.is_empty() {
            continue;
        }
        // the runs: the summary's count when no kind went to the other problem, else the first
        // runs that had one of these kinds new
        let runs = if disk_kinds.is_empty() {
            s_.runs_with_new_error_kinds.unwrap_or(0) as usize
        } else {
            runs_with_kinds(events, kinds)
        };
        error_items.push(error_lines_item(kinds, disk, runs, total, &pr, shown));
    }
    // the problems with a working disk and their error lines, then the problems of a failing
    // disk and theirs, then the rest (`from`: the place in `order` of a problem of failing runs)
    let mut placed: Vec<(Option<usize>, Item)> = items
        .into_iter()
        .enumerate()
        .map(|(n, it)| (Some(n), it))
        .collect();
    for e in error_items {
        let disk = e.problem.attention == advice::Attention::FailingDisk;
        let at = placed
            .iter()
            .position(|(_, it)| {
                let a = it.problem.attention;
                if disk {
                    a > advice::Attention::FailingDisk
                } else {
                    a >= advice::Attention::FailingDisk
                }
            })
            .unwrap_or(placed.len());
        placed.insert(at, (None, e));
    }
    let mut item_of_order: Vec<usize> = vec![0; order.len()];
    for (at, (from, _)) in placed.iter().enumerate() {
        if let Some(n) = from {
            item_of_order[*n] = at;
        }
    }
    let mut items: Vec<Item> = placed.into_iter().map(|(_, it)| it).collect();
    accept_notes(&mut items);
    let held = held_of(&pr, &first, total);
    let explore_more = explore_more(&pr, &doc.image.path, doc.config.seeds.as_deref());
    // details: which problem each group of failures is
    let mut problem_of: Vec<usize> = vec![0; groups.len()];
    for (n, &i) in order.iter().enumerate() {
        for &gi in &probs[i].groups {
            problem_of[gi] = item_of_order[n] + 1;
        }
    }
    ExStory {
        pr,
        total,
        title,
        lead,
        kinds,
        items,
        failure_problems: probs.len(),
        held,
        explore_more,
        groups,
        problem_of,
        new_kinds,
        by_tag,
        known,
    }
}

/// Milestone 531 (tentative number): the classes of the first runs in which each error kind (by
/// its signature) was new. A kind whose runs all had a failing disk came only from that disk.
pub(crate) fn error_kind_classes(
    events: Option<&Stream>,
) -> BTreeMap<String, std::collections::BTreeSet<String>> {
    let mut m: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    let Some(ev) = events else {
        return m;
    };
    for r in ev.runs().filter(|r| {
        r.role
            .as_deref()
            .is_none_or(|x| x == hydo_results::role::FIRST)
    }) {
        for f in r.findings.iter().filter(|f| {
            f.kind == hydo_results::kind::ERROR_LOG && f.status == hydo_results::status::NEW
        }) {
            m.entry(f.id.clone())
                .or_default()
                .insert(r.class.clone().unwrap_or_default());
        }
    }
    m
}

/// The first runs that had one of `kinds` new.
fn runs_with_kinds(events: Option<&Stream>, kinds: &[&hydo_results::ErrorKind]) -> usize {
    let Some(ev) = events else {
        return 0;
    };
    ev.runs()
        .filter(|r| {
            r.role
                .as_deref()
                .is_none_or(|x| x == hydo_results::role::FIRST)
        })
        .filter(|r| {
            r.findings.iter().any(|f| {
                f.kind == hydo_results::kind::ERROR_LOG
                    && f.status == hydo_results::status::NEW
                    && kinds.iter().any(|k| k.signature == f.id)
            })
        })
        .count()
}

/// The problem of the services' new error lines: `kinds`, seen in `runs` of `total` runs; `disk`:
/// each came only from runs with a failing disk (Milestone 531, tentative number).
fn error_lines_item(
    kinds: &[&hydo_results::ErrorKind],
    disk: bool,
    runs: usize,
    total: u64,
    pr: &story::Project,
    shown: &str,
) -> Item {
    let k0 = kinds[0];
    let one = advice::problem(
        "",
        &What::ErrorLine {
            service: k0.service.clone(),
            line: k0.template.clone(),
        },
        &pr.system,
        None,
        &pr.knobs,
    );
    let mut p = advice::Problem {
        title: if kinds.len() == 1 {
            one.title.clone()
        } else {
            format!(
                "Your services wrote {} kinds of error line that your list of known errors \
                 does not have",
                kinds.len()
            )
        },
        why: if kinds.len() == 1 {
            one.why.clone()
        } else {
            "Your project's list of known errors (`errors:` in `hydo.yaml`) does not have \
             these lines."
                .into()
        },
        what: if kinds.len() == 1 {
            one.what.clone()
        } else {
            String::new()
        },
        ..one
    };
    if disk {
        p.attention = advice::Attention::FailingDisk;
        p.title.push_str(", only with a failing disk");
        p.why.push_str(if kinds.len() == 1 {
            " It came only from runs in which hydo made the disk fail."
        } else {
            " They came only from runs in which hydo made the disk fail."
        });
    }
    Item {
        happens: format!("{} {}", p.what, p.why).trim().to_string(),
        problem: p,
        runs: (runs > 0).then_some((runs, total)),
        steps: Vec::new(),
        whole_run: None,
        seen: Vec::new(),
        lines: kinds
            .iter()
            .take(5)
            .map(|k| (k.service.clone(), k.template.clone(), k.new_runs))
            .collect(),
        more_lines: kinds.len().saturating_sub(5),
        command: format!("hydo errors {}", quote(shown)),
        schedule: String::new(),
        tag: None,
        run_dir: None,
        run_command: None,
        accept: Vec::new(),
        accept_note: String::new(),
        replay: None,
        link: "errors".into(),
        recording: None,
        seeds: Vec::new(),
        not_shrunk_yet: false,
        account: None,
    }
}

/// Milestone 400: the known findings of an exploration in words, one line each: its key, its
/// signature, its runs and why it is known.
pub fn known_lines(st: &ExStory) -> Vec<String> {
    st.known
        .iter()
        .map(|(k, fs)| {
            format!(
                "{} ({} run{}): {}. Why it is known: {}",
                k.key,
                fs.len(),
                if fs.len() == 1 { "" } else { "s" },
                fs[0].signature,
                k.reason
            )
        })
        .collect()
}

/// Milestone 531 (tentative number): the heading of the problems of a failing disk, and the
/// sentence under it, on the page and in `hydo report`.
pub const DISK_HEAD: &str = hydo_explore::md::DISK_HEAD;
pub const DISK_LEAD: &str = hydo_explore::md::DISK_LEAD;

/// Whether an item is the first of the problems of a failing disk in `items`.
pub fn first_of_disk(items: &[Item], n: usize) -> bool {
    items[n].problem.attention == advice::Attention::FailingDisk
        && items[..n]
            .iter()
            .all(|it| it.problem.attention != advice::Attention::FailingDisk)
}

/// The sentence before [`known_lines`].
pub const KNOWN_HEAD: &str =
    "Known findings, not re-run or shrunk (the file of --known-findings names them):";

fn exploration_page(
    dir: &Path,
    doc: &Exploration,
    events: Option<&Stream>,
    extra: &Extra,
) -> String {
    let shown = extra.shown_dir.clone();
    let st = exploration_story(dir, doc, events, &shown);
    let pr = &st.pr;
    let total = st.total;
    let mut body = top(
        &format!(
            "hydo report · {}exploration of {} run{}",
            if pr.named {
                format!("project <b>{}</b> · ", esc(&pr.label))
            } else {
                String::new()
            },
            total,
            if total == 1 { "" } else { "s" }
        ),
        &esc(&st.title),
        &esc(&st.lead),
    );
    // the problems; Milestone 531 (tentative number): those of a failing disk under a heading
    // of their own
    if st
        .items
        .first()
        .is_some_and(|it| it.problem.attention != advice::Attention::FailingDisk)
    {
        body.push_str(&h2("start", "Start here"));
    }
    for (n, it) in st.items.iter().enumerate() {
        if first_of_disk(&st.items, n) {
            body.push_str(&h2("disk", DISK_HEAD));
            body.push_str(&format!("<p class=\"muted\">{}</p>\n", esc(DISK_LEAD)));
        }
        body.push_str(&item_card(n + 1, it, it.runs, "", Some(it.link.clone())));
    }
    // Milestone 400: the known findings, apart from the problems
    if !st.known.is_empty() {
        body.push_str(&h2("known", "Known findings, not shrunk"));
        body.push_str(&format!(
            "<div class=\"card\"><p>{}</p>\n<ul>\n{}</ul></div>\n",
            esc(KNOWN_HEAD),
            known_lines(&st)
                .iter()
                .map(|l| format!("<li>{}</li>\n", esc(l)))
                .collect::<String>()
        ));
    }
    // what held
    body.push_str(&h2("held", "What held"));
    body.push_str(&exploration_rest(dir, doc, events, &st, &shown));
    page::document(&format!("{} (hydo report)", st.title), &body)
}

/// One problem's card (number `n`): what happens, the steps, what hydo saw, the error lines, the
/// command and the accept lines. `first` is HTML before the steps (Milestone 345: the merged
/// report's line of where it was seen), and `link` the id of its runs in the details.
fn item_card(
    n: usize,
    it: &Item,
    runs: Option<(usize, u64)>,
    first: &str,
    link: Option<String>,
) -> String {
    {
        let mut more = first.to_string();
        // Milestone 567 (tentative number): the failure's account in place of the steps and what
        // hydo saw
        if let Some(a) = &it.account {
            more.push_str(&account::html(a));
        } else if !it.steps.is_empty() {
            more.push_str(&format!(
                "<p class=\"when\"><b>When it happens</b>{}</p>\n{}",
                it.whole_run
                    .map(|w| format!(" <span class=\"muted\">({})</span>", esc(w)))
                    .unwrap_or_default(),
                story::steps_list(&it.steps)
            ));
        }
        if !it.seen.is_empty() && it.account.is_none() {
            more.push_str(&format!(
                "<div class=\"seen\">\n{}</div>\n",
                story::seen_lines(&it.seen)
            ));
        }
        if let Some(r) = &it.recording {
            more.push_str(&recording_html(r));
        }
        if !it.lines.is_empty() {
            more.push_str("<ul>\n");
            for (svc, line, runs) in &it.lines {
                more.push_str(&format!(
                    "<li>{} {} <span class=\"muted\">({} run{})</span></li>\n",
                    code(svc),
                    code(&cut(line, 160)),
                    runs,
                    if *runs == 1 { "" } else { "s" }
                ));
            }
            if it.more_lines > 0 {
                more.push_str(&format!("<li>and {} more</li>\n", it.more_lines));
            }
            more.push_str("</ul>\n");
        }
        card(&Card {
            n,
            problem: &it.problem,
            state: None,
            runs,
            happens: it.happens.clone(),
            more,
            command: it.command.clone(),
            after: story::faults_beside_long_word(&it.schedule)
                .map(|f| format!("<p class=\"small\">{}</p>\n", md(&f)))
                .unwrap_or_default()
                + &if it.accept.is_empty() {
                    String::new()
                } else {
                    format!(
                        "<p class=\"small\">If it is expected: {}<br>{}</p>\n",
                        it.accept
                            .iter()
                            .map(|k| code(&format!("hydo ci accept {k} --reason \"…\"")))
                            .collect::<Vec<_>>()
                            .join("<br>"),
                        md(&it.accept_note)
                    )
                },
            link,
        })
    }
}

/// An exploration's page after its problems: what held, the error paths, how much was explored,
/// what to run next, and the details for specialists.
fn exploration_rest(
    dir: &Path,
    doc: &Exploration,
    events: Option<&Stream>,
    st: &ExStory,
    shown: &str,
) -> String {
    let mut body = String::new();
    body.push_str(&held_html(st.held.as_ref()));
    // which error paths the runs reached (Milestone 306)
    if let Some(c) = &doc.paths {
        body.push_str(&h2("paths", "Which error paths ran"));
        body.push_str(&format!(
            "<div class=\"card\">\n{}</div>\n",
            paths_html(c, shown)
        ));
    }
    // how much was explored (Milestone 336)
    if let Some(s) = hydo_results::stats_of(dir) {
        body.push_str(&h2("stats", "How much was explored"));
        body.push_str(&format!(
            "<div class=\"card\">\n{}</div>\n",
            statspage::html(&s, shown)
        ));
    }
    // next
    body.push_str(&h2("next", "Next"));
    body.push_str(&format!(
        "<div class=\"card\"><p>Run more runs to look further: {}</p></div>\n",
        code(&st.explore_more)
    ));
    body.push_str(&share(&exploration_details(
        dir,
        doc,
        events,
        &st.by_tag,
        &st.groups,
        &st.problem_of,
        &st.new_kinds,
        shown,
    )));
    body
}

/// A problem's recording on the exploration's page: links to its files, beside the page in the
/// exploration's folder, and whether it shows the failure (Milestone 301).
fn recording_html(r: &Recording) -> String {
    let links: Vec<String> = r
        .files
        .iter()
        .map(|f| {
            let p = format!("{}/screens/{f}", r.dir);
            format!("<a href=\"{}\">{}</a>", esc(&p), esc(&p))
        })
        .collect();
    let mut s = if r.same {
        format!(
            "<p><b>The recording</b> <span class=\"muted\">(the same failure, recorded)</span>: {}. {} shows the video.</p>\n",
            if links.is_empty() {
                code(&format!("{}/screens/", r.dir))
            } else {
                links.join(", ")
            },
            code(&format!("hydo report --html {}", r.dir))
        )
    } else {
        format!(
            "<p><b>The recording does not show this failure.</b> With recording on, the same walk ended {}. Recording a video slows the browser, so the recorded run has timing of its own, and a failure that depends on the walk's timing can pass in it. The command below shows the failure; the video shows only the walk's actions.</p>\n",
            code(&r.verdict)
        )
    };
    if !r.same && !links.is_empty() {
        s.push_str(&format!(
            "<p class=\"small\">The recording's files: {}.</p>\n",
            links.join(", ")
        ));
    }
    s
}

/// The "reproduced" cell of a group of failures: re-runs that gave the run's fingerprint of the
/// re-runs that ran, or "not run again" (release 0.13.0's docs review).
fn replayed_cell<'a>(fs: impl IntoIterator<Item = &'a Failure>) -> String {
    let (n, replayed, repeated) = hydo_results::replay_counts(fs);
    if n == 0 {
        "known finding".to_string()
    } else if replayed == 0 {
        "not run again".to_string()
    } else if replayed == n {
        format!("{repeated}/{n}")
    } else {
        format!("{repeated}/{replayed} of {n}")
    }
}

#[allow(clippy::too_many_arguments)]
fn exploration_details(
    dir: &Path,
    doc: &Exploration,
    events: Option<&Stream>,
    by_tag: &BTreeMap<String, &Run>,
    groups: &[((String, String), Vec<&Failure>)],
    problem_of: &[usize],
    new_kinds: &[&hydo_results::ErrorKind],
    shown: &str,
) -> String {
    let s_ = &doc.summary;
    let mut f: Vec<(String, String)> = vec![("Image".into(), image_words(&doc.image))];
    f.push(("Engine".into(), engine_words(&doc.engine)));
    if let Some(h) = host_words(&doc.engine) {
        f.push(("Host CPU".into(), h));
    }
    f.push((
        "hydo".into(),
        hydo_words(doc.hydo_version.as_deref(), doc.epoch),
    ));
    let mut how = format!("{} schedules", s_.schedules);
    if let Some(seeds) = &doc.config.seeds {
        how.push_str(&format!(" from the seeds {seeds}"));
    }
    if let Some(sw) = &doc.config.sweep {
        how.push_str(&format!(", the sweep {sw}"));
    }
    how.push_str(&format!(", strategy {}", doc.config.strategy));
    f.push(("Explored".into(), esc(&how)));
    if let Some(sc) = &doc.config.schedule {
        f.push(("Schedule".into(), copy_block(sc)));
    }
    if !doc.failures.is_empty() {
        let (n, replayed, repeated) = hydo_results::replay_counts(&doc.failures);
        f.push((
            "Reproduced".into(),
            esc(&if replayed == n {
                format!("{repeated} of {n} failures gave the same fingerprint when run again")
            } else {
                format!(
                    "{repeated} of the {replayed} failures run again gave the same fingerprint \
                     ({} failures; one run again for each finding and fault class)",
                    s_.failures
                )
            }),
        ));
    }
    if let Some(n) = s_.vacuous_passes.filter(|n| *n > 0) {
        f.push((
            "Passes that checked nothing".into(),
            esc(&format!(
                "{n} runs passed without acknowledging anything to check"
            )),
        ));
    }
    if let Some(n) = s_.unfired_reactions.filter(|n| *n > 0) {
        f.push((
            "Reactions that never fired".into(),
            esc(&format!(
                "in {n} runs the schedule's reaction never fired, so those runs did not test it"
            )),
        ));
    }
    if let Some(n) = s_.refused.filter(|n| *n > 0) {
        f.push((
            "Refused".into(),
            esc(&format!(
                "{n} schedules the engine cannot run (not failures)"
            )),
        ));
    }
    if let Some(w) = s_.total_wall_s {
        f.push(("Wall time".into(), esc(&format!("{w} s"))));
    }
    f.push(("Exploration folder".into(), code(shown)));
    let mut s = format!("<div class=\"card\">{}</div>\n", facts(&f));
    if !groups.is_empty() {
        s.push_str(&h3("failures", "The failures by class and signature"));
        let shrunk = |c: &str, sig: &str| {
            doc.shrinks
                .iter()
                .any(|x| advice::shrink_group(&x.class) == c && x.signature == sig)
        };
        // a group without a minimal schedule of its own is shown in the card of the first group
        // of its problem (one problem under two verdicts: `ERROR redis restart failed` and
        // `ERROR restart after the faults (redis)`)
        let card_of: Vec<usize> = (0..groups.len())
            .map(|i| {
                let ((c, sig), _) = &groups[i];
                if shrunk(c, sig) {
                    return i;
                }
                (0..i)
                    .find(|&j| problem_of[j] == problem_of[i])
                    .unwrap_or(i)
            })
            .collect();
        let mut rows: Vec<(String, Vec<String>)> = Vec::new();
        for (i, ((c, sig), fs)) in groups.iter().enumerate() {
            let minimal = doc
                .shrinks
                .iter()
                .find(|x| advice::shrink_group(&x.class) == c.as_str() && &x.signature == sig)
                .map(|x| x.minimal.clone())
                .unwrap_or_else(|| {
                    if fs
                        .iter()
                        .any(|f| hydo_results::shrink_state::is_open(f.shrink_state.as_deref()))
                    {
                        "not shrunk yet".into()
                    } else {
                        "not shrunk".into()
                    }
                });
            rows.push((
                String::new(),
                vec![
                    format!("<a href=\"#f{}\">{}</a>", card_of[i] + 1, i + 1),
                    format!("<a href=\"#p{0}\">problem {0}</a>", problem_of[i]),
                    esc(&class_of(fs[0])),
                    format!("<span class=\"t\">{}</span>", esc(sig)),
                    fs.len().to_string(),
                    replayed_cell(fs.iter().copied()),
                    format!("<span class=\"t\">{}</span>", esc(&minimal)),
                ],
            ));
        }
        s.push_str(&table(
            &[
                "",
                "Shown as",
                "Class",
                "Signature",
                "Runs",
                "Reproduced",
                "Minimal schedule",
            ],
            &rows,
        ));
        s.push_str("<p class=\"muted\">The class names the kind of fault that led to it; the signature is the verdict with its numbers left out, so failures with the same cause fall together.</p>\n");
        for (i, ((c, sig), fs)) in groups.iter().enumerate() {
            if card_of[i] != i {
                continue;
            }
            let sh = doc
                .shrinks
                .iter()
                .find(|x| advice::shrink_group(&x.class) == c.as_str() && &x.signature == sig);
            let also: Vec<(&str, usize)> = (i + 1..groups.len())
                .filter(|&j| card_of[j] == i)
                .map(|j| (groups[j].0 .1.as_str(), groups[j].1.len()))
                .collect();
            s.push_str(&failure_card(
                i + 1,
                dir,
                doc,
                (&class_of(fs[0]), sig),
                fs,
                &also,
                sh,
                events,
                by_tag,
                shown,
            ));
        }
    }
    s.push_str(&h3("properties", "Properties over every schedule"));
    s.push_str(&coverage_html(doc.properties.as_ref()));
    s.push_str(&match &doc.properties {
        Some(t) => properties_html(t, &format!("{} schedules", t.runs)),
        None => "<p>The guest wrote no property records (the image has no assertion SDK).</p>\n"
            .to_string(),
    });
    if !new_kinds.is_empty() {
        let rows: Vec<(String, Vec<String>)> = new_kinds
            .iter()
            .take(20)
            .map(|k| {
                (
                    String::new(),
                    vec![
                        esc(&k.service),
                        format!(
                            "<span class=\"t\">{}</span>",
                            esc(&cut(&k.template, EVENT_TEXT))
                        ),
                        k.new_runs.to_string(),
                        format!(
                            "<span class=\"t\">{}</span>",
                            esc(k
                                .shrink
                                .as_ref()
                                .map(|x| x.minimal.as_str())
                                .unwrap_or(k.first_schedule.as_str()))
                        ),
                    ],
                )
            })
            .collect();
        s.push_str(&h3("errors", "New error lines"));
        s.push_str(&format!(
            "<p>{} kinds of error line that the project's list of known errors does not cover; \
             each with the smallest schedule that still writes it.</p>\n",
            new_kinds.len()
        ));
        s.push_str(&table(
            &[
                "Service",
                "Line (numbers and ids left out)",
                "Runs",
                "Smallest schedule",
            ],
            &rows,
        ));
        if new_kinds.len() > 20 {
            s.push_str(&format!(
                "<p class=\"muted\">The first 20 of {}; <code>hydo errors {}</code> lists them all.</p>\n",
                new_kinds.len(),
                esc(&quote(shown))
            ));
        }
    }
    if let Some(v) = &versions_raw(dir, hydo_results::EXPLORATION_DOC) {
        s.push_str(&h3("versions", "Versions"));
        s.push_str(&versions_html(v));
    }
    s.push_str(&footer(&pjoin(shown, hydo_results::EXPLORATION_DOC)));
    s
}

#[allow(clippy::too_many_arguments)]
fn failure_card(
    n: usize,
    dir: &Path,
    doc: &Exploration,
    (class, sig): (&str, &str),
    fs: &[&Failure],
    also: &[(&str, usize)],
    sh: Option<&Shrink>,
    events: Option<&Stream>,
    by_tag: &BTreeMap<String, &Run>,
    shown: &str,
) -> String {
    let first = fs[0];
    let kind = &first.run.verdict.kind;
    let (vc, _, _) = verdict_words(kind);
    let mut s = format!(
        "<div class=\"card\" id=\"f{n}\">\n<h3>{n}. {} {}</h3>\n<p class=\"t mono\">{}</p>\n",
        badge(vc, if kind == "error" { "error" } else { "failure" }),
        esc(class),
        esc(sig)
    );
    let schedule = sh
        .map(|x| x.minimal.as_str())
        .unwrap_or(&first.run.schedule);
    if let Some(w) = class_words(class, schedule) {
        s.push_str(&format!("<p class=\"muted\">{}</p>\n", esc(w)));
    }
    let seeds: Vec<String> = fs
        .iter()
        .filter_map(|f| f.run.seed.map(|x| x.to_string()))
        .collect();
    let (n_rep, replayed, rep) = hydo_results::replay_counts(fs.iter().copied());
    let mut f: Vec<(String, String)> = vec![
        (
            "Found in".into(),
            esc(&format!(
                "{} schedule{}{}",
                fs.len(),
                if fs.len() == 1 { "" } else { "s" },
                if seeds.is_empty() {
                    String::new()
                } else {
                    format!(
                        " (seed{} {})",
                        if seeds.len() == 1 { "" } else { "s" },
                        seeds
                            .iter()
                            .take(12)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            )),
        ),
        (
            "Reproduced".into(),
            // release 0.13.0's docs review: the re-runs that ran, never the failures that were
            // not run again (Milestone 450's one re-run per finding and class, `--repro 0`)
            if n_rep == 0 {
                badge("ok", "known finding").to_string()
                    + " <span class=\"muted\">a known finding is not run again</span>"
            } else if replayed == 0 {
                badge("warn", "not run again").to_string()
                    + " <span class=\"muted\">hydo did not run these failures again</span>"
            } else if rep < replayed {
                badge("warn", &format!("{rep} of {replayed}"))
                    + " <span class=\"muted\">a re-run gave another fingerprint: a hydo or host problem, not the system's</span>"
            } else if replayed == n_rep {
                badge("ok", "yes").to_string()
                    + " <span class=\"muted\">every re-run gave the same fingerprint</span>"
            } else {
                badge("ok", "yes").to_string()
                    + &format!(
                        " <span class=\"muted\">{replayed} of these {n_rep} failures ran again, \
                         each with the same fingerprint</span>"
                    )
            },
        ),
    ];
    if !also.is_empty() {
        f.push((
            "Also as".into(),
            also.iter()
                .map(|(sig, k)| {
                    format!(
                        "<span class=\"t\">{}</span> <span class=\"muted\">({})</span>",
                        esc(sig),
                        esc(&plural(*k as u64, "schedule"))
                    )
                })
                .collect::<Vec<_>>()
                .join("<br>"),
        ));
    }
    if first.timing_only == Some(true) {
        f.push((
            "Timing".into(),
            esc("appears only with the tick-timing change of its branch"),
        ));
    }
    let timeline_tag: Option<String>;
    if let Some(sh) = sh {
        f.push(("Minimal schedule".into(), copy_block(&sh.minimal)));
        if let Some(v) = &sh.min_verdict {
            f.push(("Its verdict".into(), code(v)));
        }
        if let Some(mc) = sh.min_class.as_ref().filter(|m| *m != class) {
            f.push((
                "Needs only".into(),
                esc(&format!(
                    "{mc} (found as {class}; the minimal schedule needs no more)"
                )),
            ));
        }
        f.push((
            "Two runs of it".into(),
            if sh.confirmed_without_fingerprint() {
                // hvx's TIMEOUT, the Mac's and KVM's exit budget (Milestone 341): no end state
                format!(
                    "{} <span class=\"muted\">no fingerprint: each run ended at the engine's limit (hvx's wall time, the exit budget of the Mac and KVM engines) before its end state was hashed</span>",
                    badge("ok", "same verdict")
                )
            } else if sh.identical {
                format!(
                    "{} {}",
                    badge("ok", "same fingerprint"),
                    code(
                        sh.confirmations
                            .first()
                            .and_then(|c| c.fp.as_deref())
                            .unwrap_or("")
                    )
                )
            } else {
                badge("warn", "different fingerprints")
            },
        ));
        let cmd = sh
            .repro_command
            .as_deref()
            .map(unquote)
            .unwrap_or_else(|| run_command(&doc.image.path, Some(&doc.engine), &sh.minimal));
        f.push(("Replay it".into(), copy_block(&cmd)));
        f.push((
            "Shrinking".into(),
            esc(&format!(
                "from seed {}, {} shrink runs",
                sh.from_seed, sh.tries
            )),
        ));
        if let Some(c) = sh.composition.as_ref().filter(|c| !c.is_empty()) {
            f.push(("Composition".into(), esc(c)));
        }
        timeline_tag = sh.confirmations.first().and_then(|c| c.tag.clone());
    } else {
        f.push(("Schedule".into(), copy_block(&first.run.schedule)));
        f.push(("Verdict".into(), code(&first.run.verdict.text)));
        f.push((
            "Replay it".into(),
            copy_block(&run_command(
                &doc.image.path,
                Some(&doc.engine),
                &first.run.schedule,
            )),
        ));
        // Milestone 387: the report came before the shrink ended
        let open = fs
            .iter()
            .any(|f| hydo_results::shrink_state::is_open(f.shrink_state.as_deref()));
        f.push((
            "Not shrunk".into(),
            esc(if open {
                "not yet: hydo wrote this report before its shrink ended; `hydo shrink` with the \
                 exploration's folder and the problem's number shrinks it"
            } else if kind == "error" {
                "hydo shrinks failed checks, not runs that ended with an error"
            } else {
                "the exploration did not shrink this one"
            }),
        ));
        timeline_tag = first.run.tag.clone();
    }
    s.push_str(&facts(&f));
    // the explorer's replay of this card's runs (Milestone 247), of the first that has one
    let replayed = fs
        .iter()
        .copied()
        .chain(
            doc.failures
                .iter()
                .filter(|f| also.iter().any(|(sig, _)| *sig == f.signature)),
        )
        .find_map(|f| {
            let t = f.run.tag.as_deref()?;
            diagnosis_of(dir, t, &f.run.verdict.text).map(|d| (t, d))
        });
    if let Some(d) = first
        .run
        .diagnosis
        .as_ref()
        .or(replayed.as_ref().map(|(_, d)| d))
    {
        s.push_str(&format!(
            "<p><b>Why it failed:</b> {}</p>\n",
            esc(&d.summary)
        ));
    }
    if let Some((t, _)) = &replayed {
        s.push_str(&format!(
            "<p class=\"muted\">hydo ran the schedule of the run {} again to read the service&#39;s \
             log: {}</p>\n",
            code(t),
            code(&pjoin(&pjoin(shown, REPLAYS), t))
        ));
    }
    if n > DETAILED {
        s.push_str(&format!(
            "<p class=\"muted\">This page shows the timelines of the first {DETAILED} failures. \
             For this one, run the command above with <code>--out DIR</code>, then \
             <code>hydo report --html DIR</code>.</p>\n"
        ));
        s.push_str("</div>\n");
        return s;
    }
    if let Some(tag) = timeline_tag {
        if let Some(run) = by_tag.get(&tag) {
            let evs = events_of(dir, run, &RunFiles::explorer(&tag));
            if !evs.is_empty() {
                s.push_str(&format!(
                    "<details{}><summary>What happened in the run {}</summary>\n",
                    if n == 1 { " open" } else { "" },
                    code(&tag)
                ));
                s.push_str(&timeline_html(
                    &format!("tl-{n}"),
                    &evs,
                    &format!(
                        "Its files are <code>consoles/{}.*</code> in {}.",
                        esc(&tag),
                        code(shown)
                    ),
                ));
                s.push_str("</details>\n");
            }
            // Milestone 334: a walk's filmstrip of that run, from the explorer's
            // `consoles/<tag>.screens/`
            let film = film_html(
                &dir.join("consoles").join(format!("{tag}.screens")),
                &run.verdict.text,
                &format!("{shown}/consoles/{tag}.screens/"),
            );
            if !film.is_empty() {
                s.push_str(&format!(
                    "<details{}><summary>The walk of the run {}, action by action</summary>\n{film}</details>\n",
                    if n == 1 { " open" } else { "" },
                    code(&tag)
                ));
            }
        }
    }
    if let Some(sh) = sh {
        match shrink_neighbour(dir, sh, events, by_tag) {
            Some((d, how, a, b)) => {
                s.push_str("<h4>Against its closest passing neighbour</h4>\n");
                s.push_str(&format!(
                    "<p class=\"muted\">While shrinking, hydo also ran schedules one step simpler than the minimal one, and they passed. This compares the minimal schedule's run {} with the passing run {}, the one that stays the same for longest.</p>\n",
                    code(&a),
                    code(&b)
                ));
                s.push_str(&diff_html(&d, Some(&how), "the failing run", "the passing run"));
            }
            None => s.push_str(
                "<p class=\"muted\">No passing neighbour of the minimal schedule is recorded; <code>hydo explain IMAGE \"SCHEDULE\"</code> runs them.</p>\n",
            ),
        }
    }
    s.push_str("</div>\n");
    s
}

// ---------------------------------------------------------------- a CI run

fn state_words(s: &str) -> (&'static str, &'static str, &'static str) {
    match s {
        "new" => (
            "bad",
            "new",
            "Found on this commit; the base commit passes the same schedule.",
        ),
        "pre-existing" => (
            "warn",
            "pre-existing",
            "The base commit fails the same way: this change did not cause it.",
        ),
        "present" => (
            "warn",
            "still present",
            "A finding of the base commit that still fails here.",
        ),
        "changed" => (
            "warn",
            "changed",
            "A finding of the base commit whose minimal schedule now fails in another way.",
        ),
        "fixed" => (
            "ok",
            "fixed",
            "A finding of the base commit whose minimal schedule passes here.",
        ),
        "unverified" => (
            "note",
            "unverified",
            "hydo could not replay its schedule to decide.",
        ),
        _ => ("note", "unknown", ""),
    }
}

fn proof_words(p: &str) -> &'static str {
    match p {
        "base-replay-ok" => "its minimal schedule passes on the base commit's image",
        "base-replay-fails" => "its minimal schedule fails the same way on the base commit's image",
        "base-replay-other" => {
            "its minimal schedule fails in another way on the base commit's image"
        }
        "base-refused" => "the base commit's image cannot run its schedule",
        "base-run" => "the base commit's own CI run had it",
        "head-replay-ok" => "its minimal schedule passes on this commit's image",
        "head-replay-fails" => "its minimal schedule still fails on this commit's image",
        "head-replay-other" => "its minimal schedule fails in another way on this commit's image",
        "no-base" => "there is no base commit to compare with",
        "no-replay" => "it was not replayed",
        _ => "",
    }
}

fn ci_finding_card(n: usize, dir: &Path, f: &CiFinding) -> String {
    let (c, w, what) = state_words(&f.state);
    let mut s = format!(
        "<div class=\"card\" id=\"f{n}\">\n<h3>{n}. {} {}</h3>\n<p>{}</p>\n",
        badge(c, w),
        esc(&f.kind),
        esc(what)
    );
    let mut rows: Vec<(String, String)> = vec![(
        "Finding".into(),
        format!("<span class=\"t mono\">{}</span>", esc(&f.title)),
    )];
    if let Some(p) = &f.proof {
        let words = proof_words(p);
        rows.push((
            "How hydo knows".into(),
            if words.is_empty() {
                code(p)
            } else {
                format!("{} {}", esc(words), code(p))
            },
        ));
    }
    rows.push(("Minimal schedule".into(), copy_block(&f.minimal)));
    if let Some(r) = &f.repro {
        rows.push(("Replay it".into(), copy_block(&unquote(r))));
    }
    if !f.classes.is_empty() {
        rows.push(("Classes".into(), esc(&f.classes.join(", "))));
    }
    if let Some(r) = &f.renamed_from {
        rows.push((
            "Probably renamed".into(),
            format!("the same minimal schedule as {}", code(r)),
        ));
    }
    rows.push(("Key".into(), code(&f.key)));
    s.push_str(&facts(&rows));
    if !f.replays.is_empty() {
        let rr: Vec<(String, Vec<String>)> = f
            .replays
            .iter()
            .map(|r| {
                (
                    String::new(),
                    vec![
                        esc(if r.on == "base" {
                            "the base commit"
                        } else {
                            "this commit"
                        }),
                        format!(
                            "<span class=\"t\">{}</span>",
                            esc(r
                                .verdict
                                .as_deref()
                                .or(r.refused.as_deref())
                                .unwrap_or("no result"))
                        ),
                        format!(
                            "<code class=\"fp\">{}</code>",
                            esc(r.fp.as_deref().unwrap_or(""))
                        ),
                    ],
                )
            })
            .collect();
        s.push_str("<h4>The replays that decided it</h4>\n");
        s.push_str(&table(&["On", "Verdict", "Fingerprint"], &rr));
    }
    if let Some(d) = &f.diff {
        let (t, _) = cut_bytes(d, MAX_LOG);
        s.push_str("<h4>Where the base and this commit first differ on it</h4>\n");
        s.push_str(&format!("<pre>{}</pre>\n", esc(&t)));
    }
    if n <= DETAILED {
        let head = f
            .replays
            .iter()
            .filter(|r| r.on == "head")
            .find_map(|r| r.dir.as_ref())
            .map(|d| dir.join(d))
            .filter(|d| d.join(hydo_results::RUN_DOC).is_file());
        if let Some(hd) = head {
            if let Ok(run) = hydo_results::reader::read_run(&hd.join(hydo_results::RUN_DOC)) {
                let evs = events_of(&hd, &run, &RunFiles::default());
                if !evs.is_empty() {
                    s.push_str(&format!(
                        "<details{}><summary>What happened in this commit's replay</summary>\n",
                        if n == 1 { " open" } else { "" }
                    ));
                    s.push_str(&timeline_html(&format!("tl-{n}"), &evs, ""));
                    s.push_str("</details>\n");
                }
            }
        }
    }
    s.push_str("</div>\n");
    s
}

/// A CI finding's state against the base commit, in plain words: the label and one sentence.
fn state_plain(s: &str) -> (&'static str, &'static str, &'static str) {
    match s {
        "new" => (
            "bad",
            "New in this change",
            "The base commit passes the same run, so this change brought it.",
        ),
        "pre-existing" => (
            "warn",
            "Already on the base commit",
            "The base commit fails the same way, so this change did not cause it.",
        ),
        "present" => (
            "warn",
            "Still there",
            "The base commit had it, and it still fails here.",
        ),
        "changed" => (
            "warn",
            "Changed",
            "The base commit had it, and the same run now fails in another way.",
        ),
        "fixed" => (
            "ok",
            "Fixed by this change",
            "The base commit had it, and the same run passes here.",
        ),
        "reappeared" => (
            "bad",
            "Back again",
            "It was fixed once, and this change brings it back.",
        ),
        "unverified" => (
            "note",
            "Not compared",
            "hydo could not run it on the base commit to compare.",
        ),
        _ => ("note", "Not compared", ""),
    }
}

/// The fault kinds a CI run drew, from its coverage counts.
fn coverage_kinds(c: &BTreeMap<String, u64>) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for k in c.keys() {
        let w = match k.as_str() {
            "C" | "cf" => "power cuts",
            "K" | "X" => "crashes",
            "P" => "pauses",
            "N" | "O" => "network faults",
            "T" => "clock jumps",
            "H" => "outside services that misbehave",
            "F" => "freezes",
            "G" => "damaged files",
            "L" => "power losses of one service",
            "disk" => "disk faults",
            "tj" => "late timer interrupts",
            "A" => "faults at reported events",
            _ => continue,
        };
        if !v.contains(&w) {
            v.push(w);
        }
    }
    v
}

fn ci_page(dir: &Path, doc: &CiRun, extra: &Extra) -> String {
    let shown = extra.shown_dir.clone();
    let o = &doc.outcome;
    let mut pr = story::project(dir, doc.image.path.as_deref(), &[]);
    if pr.label == "your system" {
        pr.label = doc.project.name.clone();
        pr.system = story::capitalize(&doc.project.name);
        pr.named = true;
    }
    // the image is in the CI cache: the replay runs in the project after `hydo build`
    pr.folder = Some(doc.project.name.clone());
    pr.needs_build = true;
    let sm = &doc.summary;
    // Milestone 533 (tentative number): the findings seen only with a failing disk, which do not
    // fail the run, are counted and shown apart (a fixed or accepted one keeps its place)
    let dk = |f: &CiFinding| {
        f.state != "fixed" && f.state != "accepted" && crate::ci::run::disk_only(doc, f)
    };
    let fresh = |f: &&CiFinding| f.state == "new" || f.state == "reappeared";
    let new = doc.findings.iter().filter(fresh).filter(|f| !dk(f)).count();
    let new_disk = doc.findings.iter().filter(fresh).filter(|f| dk(f)).count();
    let title = if o.exit > 1 {
        "The CI run could not finish".to_string()
    } else if new > 0 && new_disk > 0 {
        format!(
            "This change brings {new} new problem{} to {}, and {new_disk} more only with a \
             failing disk",
            if new == 1 { "" } else { "s" },
            pr.system
        )
    } else if new > 0 {
        format!(
            "This change brings {new} new problem{} to {}",
            if new == 1 { "" } else { "s" },
            pr.system
        )
    } else if new_disk > 0 {
        format!(
            "This change brings {new_disk} new problem{} to {}, {} only with a failing disk",
            if new_disk == 1 { "" } else { "s" },
            pr.system,
            if new_disk == 1 { "seen" } else { "each" }
        )
    } else if sm.findings > 0 {
        format!("This change brings no new problem to {}", pr.system)
    } else {
        format!("hydo found no problem in this change to {}", pr.system)
    };
    let kinds = coverage_kinds(&doc.coverage.faults);
    let mut lead = format!(
        "hydo ran {} {} time{} on this commit, each time with different faults{}.",
        pr.system,
        sm.runs,
        if sm.runs == 1 { "" } else { "s" },
        if kinds.is_empty() {
            String::new()
        } else {
            format!(
                ": {}",
                describe::and_list(&kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>())
            )
        }
    );
    if sm.findings > 0 {
        lead.push_str(&format!(
            " It found {} problem{}{}.",
            sm.findings,
            if sm.findings == 1 { "" } else { "s" },
            match &doc.base {
                Some(_) => " and ran each one on the base commit too, to see whether this change brought it",
                None => "",
            }
        ));
    }
    lead.push_str(match o.exit {
        0 => " The CI check passes.",
        1 => " The CI check fails.",
        _ => " The CI check could not decide.",
    });
    let mut where_ = format!("project <b>{}</b> · CI run", esc(&doc.project.name));
    if let Some(b) = &doc.branch {
        where_.push_str(&format!(" on {}", code(b)));
    }
    if let Some(c) = &doc.commit {
        where_.push_str(&format!(", commit {}", code(&cut(c, 13))));
    }
    let mut body = top(
        &format!("hydo report · {where_}"),
        &esc(&title),
        &esc(&lead),
    );
    // the findings as problems, the new ones first
    let rank = |s: &str| match s {
        "new" | "reappeared" => 0,
        "changed" => 1,
        "pre-existing" | "present" | "unverified" => 2,
        _ => 3,
    };
    let mut cards: Vec<(usize, advice::Problem, &CiFinding)> = doc
        .findings
        .iter()
        .enumerate()
        .map(|(i, f)| {
            // the head replay's own result, for the check's words
            let head = f
                .replays
                .iter()
                .filter(|r| r.on == "head")
                .find_map(|r| r.dir.as_ref())
                .map(|d| dir.join(d).join(hydo_results::RUN_DOC))
                .and_then(|p| hydo_results::reader::read_run(&p).ok());
            let verdict = f
                .replays
                .iter()
                .filter(|r| r.on == "head")
                .find_map(|r| r.verdict.clone())
                .unwrap_or_else(|| f.title.clone());
            let what = match &head {
                Some(r) => story::what_of(r, &pr),
                None => advice::what_of(&verdict, &[]),
            };
            let class = f.classes.first().cloned().unwrap_or_default();
            let p = advice::problem(
                &class,
                &what,
                &pr.system,
                Schedule::parse(&f.minimal).ok().as_ref(),
                &pr.knobs,
            );
            (i, p, f)
        })
        .collect();
    cards.sort_by_key(|(i, p, f)| (dk(f), rank(&f.state), p.attention, *i));
    if cards.first().is_some_and(|(_, _, f)| !dk(f)) {
        body.push_str(&h2("start", "Start here"));
    }
    let mut keys: Vec<String> = Vec::new();
    let mut disk_said = false;
    for (n, (i, p, f)) in cards.iter().enumerate() {
        // Milestone 533 (tentative number): the findings of a failing disk under their heading
        if dk(f) && !disk_said {
            body.push_str(&h2("disk", DISK_HEAD));
            body.push_str(&format!(
                "<p class=\"muted\">{} They do not fail this check: {} makes them fail.</p>\n",
                esc(DISK_LEAD),
                code("hydo ci run --fail-on-failing-disk")
            ));
            disk_said = true;
        }
        let (sc, sw, ss) = state_plain(&f.state);
        let mut happens = format!("{} {}", ss, p.what);
        if let Some(a) = &f.accepted {
            happens.push_str(&format!(" Accepted: {}", a.reason));
        }
        let mut after = String::new();
        if f.state != "fixed" && f.accepted.is_none() {
            after.push_str(&format!(
                "<p class=\"small\">If it is expected: {}</p>\n",
                code(&format!("hydo ci accept {} --reason \"…\"", f.key))
            ));
            keys.push(f.key.clone());
        }
        body.push_str(&card(&Card {
            n: n + 1,
            problem: p,
            state: Some(pill(sc, sw)),
            runs: None,
            happens: happens.trim().to_string(),
            more: String::new(),
            command: story::replay_command(&pr, None, Some(&doc.engine), &f.minimal),
            after,
            link: Some(format!("f{}", i + 1)),
        }));
    }
    // what held
    body.push_str(&h2("held", "What held"));
    let expl = doc
        .artifacts
        .exploration
        .as_ref()
        .map(|e| dir.join(e).join(hydo_results::EXPLORATION_DOC))
        .and_then(|p| hydo_results::reader::read_exploration(&p).ok());
    let mut s = String::from("<div class=\"card\">\n");
    s.push_str(&format!(
        "<p>{}{} of {} runs passed every check.</p>\n",
        pill(if sm.failures < sm.runs { "ok" } else { "bad" }, "Passed"),
        sm.runs.saturating_sub(sm.failures),
        sm.runs
    ));
    s.push_str("</div>\n");
    body.push_str(&s);
    if !doc.regressions.is_empty() {
        let bad = doc.regressions.iter().filter(|r| !r.as_expected).count();
        body.push_str(&format!(
            "<p>Your saved runs: {} of {} ended as expected.</p>\n",
            doc.regressions.len() - bad,
            doc.regressions.len()
        ));
    }
    // next
    body.push_str(&h2("next", "Next"));
    let mut s = String::from("<div class=\"card\">\n");
    if let Some(k) = keys.first() {
        s.push_str(&format!(
            "<p>Accept a problem you consider expected, so that it no longer fails your CI: {}</p>\n",
            code(&format!("hydo ci accept {k} --reason \"…\""))
        ));
    }
    s.push_str(&format!(
        "<p>Compare two CI runs without running anything: {}</p>\n",
        code("hydo ci compare BASE-DIR HEAD-DIR")
    ));
    s.push_str("</div>\n");
    body.push_str(&s);
    body.push_str(&share(&ci_details(dir, doc, expl.as_ref(), &shown)));
    page::document(&format!("{title} (hydo report)"), &body)
}

fn ci_details(dir: &Path, doc: &CiRun, expl: Option<&Exploration>, shown: &str) -> String {
    let o = &doc.outcome;
    let (oc, ow) = match o.exit {
        0 => ("ok", "passed"),
        1 => ("bad", "failed"),
        _ => ("warn", "could not be completed"),
    };
    let mut f: Vec<(String, String)> = vec![(
        "Result".into(),
        format!(
            "{}{}",
            badge(oc, ow),
            if o.failed_by.is_empty() {
                String::new()
            } else {
                format!(
                    "<ul>{}</ul>",
                    o.failed_by
                        .iter()
                        .map(|x| format!("<li>{}</li>", esc(x)))
                        .collect::<String>()
                )
            }
        ),
    )];
    if !o.fail_on.is_empty() {
        f.push((
            "Fails on".into(),
            esc(&format!(
                "findings that are {}{}",
                o.fail_on.join(", "),
                if o.fail_on_failing_disk {
                    ", also those seen only with a failing disk"
                } else if !o.failing_disk.is_empty() {
                    ", except those seen only with a failing disk"
                } else {
                    ""
                }
            )),
        ));
    }
    // Milestone 533 (tentative number): what the policy left out
    if !o.failing_disk.is_empty() {
        f.push((
            "Not failed on (only with a failing disk)".into(),
            format!(
                "<ul>{}</ul>",
                o.failing_disk
                    .iter()
                    .map(|x| format!("<li>{}</li>", esc(x)))
                    .collect::<String>()
            ),
        ));
    }
    f.push((
        "Project".into(),
        format!(
            "{} {}",
            esc(&doc.project.name),
            code(&format!("{}/{}", doc.project.dir, doc.project.manifest))
        ),
    ));
    let mut commit = String::new();
    if let Some(c) = &doc.commit {
        commit.push_str(&code(&cut(c, 13)));
    }
    if let Some(b) = &doc.branch {
        commit.push_str(&format!(" on {}", code(b)));
    }
    if let Some(ch) = &doc.change {
        commit.push_str(&format!(", change {}", esc(ch)));
    }
    f.push((
        "Commit".into(),
        format!(
            "{commit} <span class=\"muted\">({})</span>",
            esc(&doc.trigger)
        ),
    ));
    match &doc.base {
        Some(b) => {
            let mut t = String::new();
            if let Some(c) = &b.commit {
                t.push_str(&code(&cut(c, 13)));
            }
            if let Some(br) = &b.branch {
                t.push_str(&format!(" on {}", code(br)));
            }
            t.push_str(&format!(
                " <span class=\"muted\">({})</span>",
                esc(match b.findings_from.as_str() {
                    "base-run" => "its findings from its own CI run",
                    "explored" => "explored here with the same budget",
                    "none" => "no findings of its own",
                    other => other,
                })
            ));
            if let Some(m) = &b.missing {
                t.push_str(&format!(" {}", esc(m)));
            }
            f.push(("Base commit".into(), t));
        }
        None => f.push(("Base commit".into(), esc("none: no comparison"))),
    }
    f.push(("CI system".into(), {
        let mut t = esc(&doc.ci.name);
        if let Some(id) = &doc.ci.run_id {
            t.push_str(&format!(" job {}", code(id)));
        }
        if let Some(u) = &doc.ci.run_url {
            t.push_str(&format!(" {}", code(u)));
        }
        t
    }));
    f.push(("Engine".into(), engine_words(&doc.engine)));
    if let Some(h) = host_words(&doc.engine) {
        f.push(("Host CPU".into(), h));
    }
    f.push((
        "hydo".into(),
        hydo_words(Some(&doc.hydo.version), Some(doc.hydo.epoch)),
    ));
    f.push((
        "Budget".into(),
        esc(&format!(
            "the {} mode: seeds {}, strategy {}{}",
            doc.budget.mode,
            doc.budget.seeds,
            doc.budget.strategy,
            if doc.budget.options.is_empty() {
                String::new()
            } else {
                format!(", {}", doc.budget.options.join(" "))
            }
        )),
    ));
    let sm = &doc.summary;
    f.push((
        "Explored".into(),
        esc(&format!(
            "{}, {}, {}, {} to compare with the base, {} s",
            plural(sm.runs, "run"),
            plural(sm.failures, "failing first run"),
            plural(sm.findings, "finding"),
            plural(sm.replays, "replay"),
            sm.wall_s
        )),
    ));
    f.push(("Output folder".into(), code(shown)));
    let mut s = format!("<div class=\"card\">{}</div>\n", facts(&f));
    s.push_str(&h3("findings", "Findings against the base commit"));
    if doc.findings.is_empty() {
        s.push_str("<p>No findings: every schedule passed its checks.</p>\n");
    } else {
        for (i, x) in doc.findings.iter().enumerate() {
            s.push_str(&ci_finding_card(i + 1, dir, x));
        }
    }
    if !doc.nondeterminism.is_empty() {
        s.push_str("<h4>Runs that did not reproduce</h4>\n<p>These failures gave another fingerprint when run again. That is a problem of hydo or of the host, never a finding of the project.</p>\n<ul>\n");
        for x in &doc.nondeterminism {
            s.push_str(&format!(
                "<li>{} {} then {}</li>\n",
                code(&x.schedule),
                code(&x.fp),
                esc(&x.rerun_fps.join(", "))
            ));
        }
        s.push_str("</ul>\n");
    }
    if !doc.regressions.is_empty() {
        let rows: Vec<(String, Vec<String>)> = doc
            .regressions
            .iter()
            .map(|r| {
                (
                    String::new(),
                    vec![
                        if r.as_expected {
                            badge("ok", "as expected")
                        } else {
                            badge("bad", "not as expected")
                        },
                        esc(&r.name),
                        format!("<span class=\"t\">{}</span>", esc(&r.schedule)),
                        esc(&r.expect),
                        format!(
                            "<span class=\"t\">{}</span>",
                            esc(r.verdict.as_deref().or(r.error.as_deref()).unwrap_or(""))
                        ),
                    ],
                )
            })
            .collect();
        s.push_str(&h3("regressions", "Saved regressions"));
        s.push_str(&table(
            &["Result", "Name", "Schedule", "Expected", "Got"],
            &rows,
        ));
    }
    s.push_str(&h3("properties", "Properties"));
    match expl.and_then(|e| e.properties.as_ref()) {
        Some(t) => s.push_str(&properties_html(t, &format!("{} schedules", t.runs))),
        None => match &doc.coverage.properties {
            Some(p) => {
                s.push_str(&format!(
                    "<p>{} properties declared, {} reached.</p>\n",
                    p.declared, p.reached
                ));
                if !p.not_exercised.is_empty() {
                    s.push_str(&format!(
                        "<p>Never reached: {}</p>\n",
                        p.not_exercised
                            .iter()
                            .map(|x| code(x))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            None => s.push_str("<p>No property records.</p>\n"),
        },
    }
    if !doc.coverage.faults.is_empty() {
        s.push_str(&format!(
            "<p class=\"muted\">Faults the schedules drew, by kind: {}.</p>\n",
            esc(&doc
                .coverage
                .faults
                .iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", "))
        ));
    }
    if let Some(v) = &versions_raw(dir, "ci-run.json") {
        s.push_str(&h3("versions", "Versions"));
        s.push_str(&versions_html(v));
    }
    s.push_str(&footer(&pjoin(shown, "ci-run.json")));
    s
}
