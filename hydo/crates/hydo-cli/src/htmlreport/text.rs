//! The terminal's words for an exploration (Milestone 230): `hydo report` prints the problems as
//! the page shows them, and `hydo explore` in a terminal ends with two lines that count them. Both
//! come from the page's own story ([`super::exploration_story`]), so the terminal, the page and
//! the advice never disagree. The technical report stays in `report.md` and in
//! `hydo report --details`.

use super::page::plain;
use super::{story, ExStory};
use crate::ctx::{pjoin, OUT};
use crate::inspect::drive::RunFiles;
use crate::inspect::work::quote;
use hydo_explore::advice;
use hydo_results::{Exploration, Run, Stream};
use hydo_schedule::Schedule;
use std::path::Path;

/// The width the sentences are wrapped to (commands are never wrapped).
const WIDTH: usize = 80;
/// The indent of a problem's lines.
const INDENT: &str = "   ";
/// The indent of a problem's numbered steps, under its own number.
const STEPS: &str = "     ";

/// `text` without backquotes, wrapped to [`WIDTH`] with `indent` before every line.
fn wrap(text: &str, indent: &str) -> String {
    hang(indent, text, indent)
}

/// `text` without backquotes, wrapped to [`WIDTH`] (for the merged report).
pub(super) fn wrapped(text: &str) -> String {
    wrap(text, "")
}

/// [`hang`] for the account (Milestone 567).
pub(super) fn wrap_with(text: &str, first: &str, indent: &str) -> String {
    hang(first, text, indent)
}

/// `text` without backquotes, wrapped to [`WIDTH`]: `first` before the first line and `indent`
/// before the others.
fn hang(first: &str, text: &str, indent: &str) -> String {
    let mut out = String::new();
    let mut line = String::new();
    let mut lead = first;
    for w in plain(text).split_whitespace() {
        if !line.is_empty()
            && lead.chars().count() + line.chars().count() + 1 + w.chars().count() > WIDTH
        {
            out.push_str(lead);
            out.push_str(&line);
            out.push('\n');
            line.clear();
            lead = indent;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        out.push_str(lead);
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// A `hydo` command on the exploration's directory: without it when it is the default one.
fn on_dir(cmd: &str, shown: &str) -> String {
    if shown == pjoin(OUT, "explore") {
        cmd.to_string()
    } else {
        format!("{cmd} {}", quote(shown))
    }
}

/// The sentence of how the failing runs replayed.
fn replayed(doc: &Exploration, shown: &str) -> Option<String> {
    Some(replay_sentence(
        doc,
        &on_dir("hydo report --details", shown),
    ))
    .filter(|s| !s.is_empty())
}

/// How the failing runs replayed, in one or two sentences, or "" without a failure that is not
/// a known finding (Milestone 400: a known finding's runs are not replayed). It counts the
/// replays that ran (release 0.13.0's docs review): since Milestone 450 (tentative number) hydo
/// replays one failure of each finding and class, and `--repro 0` replays none, so it never says
/// that a failure replayed when it was not run again. `details` names where the failures that
/// did not repeat are listed.
pub(crate) fn replay_sentence(doc: &Exploration, details: &str) -> String {
    let (n, replayed, repeated) = hydo_results::replay_counts(&doc.failures);
    if n == 0 {
        return String::new();
    }
    if replayed == 0 {
        return if n == 1 {
            "hydo did not replay the failing run.".to_string()
        } else {
            "hydo did not replay the failing runs.".to_string()
        };
    }
    if repeated < replayed {
        return format!(
            "{} of the {replayed} failing runs that hydo replayed did not fail the same way: {details} \
             lists them.",
            replayed - repeated
        );
    }
    if replayed == n {
        if n == 1 {
            "The failing run failed again the same way when hydo replayed it.".to_string()
        } else {
            "Each failing run failed again the same way when hydo replayed it.".to_string()
        }
    } else {
        format!(
            "hydo replayed {replayed} of the {n} failing runs, one for each finding and fault \
             class, and each replay failed again the same way."
        )
    }
}

/// `hydo report` of an exploration in the terminal.
pub fn exploration(dir: &Path, doc: &Exploration, events: Option<&Stream>, shown: &str) -> String {
    let st = super::exploration_story(dir, doc, events, shown);
    render(&st, doc, shown, hydo_results::stats_of(dir).as_ref())
}

fn render(
    st: &ExStory,
    doc: &Exploration,
    shown: &str,
    stats: Option<&hydo_results::StatsDoc>,
) -> String {
    let s = &doc.summary;
    let mut o = String::new();
    // the headline and what the runs had
    let mut head = st.title.clone();
    if s.failures > 0 {
        head.push_str(&format!(" ({} of {} runs failed)", s.failures, st.total));
    }
    // Milestone 531 (tentative number): a headline that counts a failing disk's problems too
    // can be wider than a terminal
    o.push_str(&wrap(&head, ""));
    let mut lead = String::new();
    if !st.kinds.is_empty() {
        lead.push_str(&format!(
            "Faults tried: {}.",
            hydo_schedule::describe::and_list(
                &st.kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>()
            )
        ));
    }
    if let Some(r) = replayed(doc, shown) {
        if !lead.is_empty() {
            lead.push(' ');
        }
        lead.push_str(&r);
    }
    o.push_str(&wrap(&lead, ""));
    // the problems; Milestone 531 (tentative number): those of a failing disk after a line of
    // their own
    for (n, it) in st.items.iter().enumerate() {
        if super::first_of_disk(&st.items, n) {
            o.push('\n');
            o.push_str(super::DISK_HEAD);
            o.push('\n');
            o.push_str(&wrap(super::DISK_LEAD, ""));
        }
        let mut label = it.problem.attention.words().to_string();
        if let Some((k, of)) = it.runs {
            label.push_str(&format!(
                ", {k} of {of} run{}",
                if of == 1 { "" } else { "s" }
            ));
        }
        o.push_str(&item(n + 1, it, &label, shown, n + 1));
    }
    // Milestone 400: the known findings, apart from the problems
    if !st.known.is_empty() {
        o.push('\n');
        o.push_str(&wrap(super::KNOWN_HEAD, ""));
        for l in super::known_lines(st) {
            o.push_str(&hang(&format!("{INDENT}- "), &l, STEPS));
        }
    }
    // Milestone 355: runs whose reaction never fired tested nothing of it
    if let Some(n) = s.unfired_reactions.filter(|n| *n > 0) {
        o.push('\n');
        o.push_str(&wrap(
            &format!(
                "Reactions that never fired: in {n} of {} runs the schedule's reaction (A=) never \
                 fired, because its event did not come after it was armed. Those runs did not \
                 test the reaction; each run's record in events.jsonl names it.",
                st.total
            ),
            "",
        ));
    }
    tail(&mut o, st, shown, stats);
    o
}

/// One problem's block: its number `n`, title and `label`, what happens, the steps, what hydo
/// saw, the command, and the lines that name the exploration `shown` (its problem `own`: the
/// number `hydo inspect diagnose` takes there). Milestone 345: also the merged report's.
pub(super) fn item(n: usize, it: &super::Item, label: &str, shown: &str, own: usize) -> String {
    let mut o = String::new();
    {
        o.push('\n');
        let num = format!("{n}. ");
        o.push_str(&hang(&num, &it.problem.title, INDENT));
        if INDENT.len() + label.chars().count() < WIDTH {
            o.push_str(&format!("{INDENT}{label}.\n"));
        } else {
            o.push_str(&wrap(&format!("{label}."), INDENT));
        }
        // Milestone 567 (tentative number): the failure's account, in place of the steps, what
        // hydo saw and the advice
        if let Some(a) = &it.account {
            o.push_str(&super::account::parts(a, INDENT));
            return item_tail(o, it, shown, own);
        }
        if !it.happens.is_empty() {
            o.push_str(&wrap(&it.happens, INDENT));
        }
        if !it.steps.is_empty() {
            let head = match it.whole_run {
                Some(w) => format!("When it happens ({w}):"),
                None => "When it happens:".to_string(),
            };
            o.push_str(&wrap(&head, INDENT));
            o.push_str(&numbered(&it.steps, STEPS));
        }
        o.push_str(&seen(&it.seen, INDENT));
        // one new kind is already in the sentence
        let list: &[(String, String, u64)] = if it.lines.len() > 1 { &it.lines } else { &[] };
        for (svc, line, runs) in list {
            let l = super::page::cut(line, 100);
            o.push_str(&format!(
                "{INDENT}- {svc}: {l} ({runs} run{})\n",
                if *runs == 1 { "" } else { "s" }
            ));
        }
        if it.more_lines > 0 {
            o.push_str(&format!("{INDENT}- and {} more\n", it.more_lines));
        }
        o.push_str(&wrap(&format!("Is it a bug? {}", it.problem.todo), INDENT));
        let again = if it.link == "errors" {
            "See them"
        } else {
            "See it again"
        };
        o.push_str(&format!("{INDENT}{again}: {}\n", it.command));
    }
    item_tail(o, it, shown, own)
}

/// The lines of a problem after its words: the shrink that has not ended, the faults that a
/// long composition word hides, the run directory and the accept lines.
fn item_tail(mut o: String, it: &super::Item, shown: &str, own: usize) -> String {
    {
        // Milestone 387: the report came before this problem's shrink ended
        if it.not_shrunk_yet {
            o.push_str(&format!(
                "{INDENT}Not shrunk yet: hydo shrink {} --problem {own}\n",
                crate::inspect::work::quote(shown),
            ));
        }
        if let Some(f) = story::faults_beside_long_word(&it.schedule) {
            o.push_str(&wrap(&f, INDENT));
        }
        // Milestone 324: an exploration keeps no run directory of a problem; say how to get one
        if let Some(c) = &it.run_command {
            o.push_str(&format!(
                "{INDENT}Why it failed: hydo inspect diagnose {} --problem {own} --text\n",
                crate::inspect::work::quote(shown),
            ));
            o.push_str(&format!("{INDENT}A run directory of it: {c}\n"));
        }
        if let Some(r) = &it.recording {
            o.push_str(&wrap(&r.words(shown), INDENT));
        }
        for k in &it.accept {
            o.push_str(&format!(
                "{INDENT}If it is expected: hydo ci accept {k} --reason \"…\"\n"
            ));
        }
        if !it.accept_note.is_empty() {
            o.push_str(&wrap(&it.accept_note, INDENT));
        }
    }
    o
}

/// What held, how much was explored, and what to run next.
fn tail(o: &mut String, st: &ExStory, shown: &str, stats: Option<&hydo_results::StatsDoc>) {
    // what held
    if let Some(h) = &st.held {
        o.push('\n');
        o.push_str(&wrap(&format!("What held: {}", h.words()), ""));
    }
    // Milestone 336: how much was explored, and whether more runs would show more
    if let Some(s) = stats {
        o.push_str("\nHow much was explored:\n");
        for l in hydo_explore::stats::short_text(s) {
            o.push_str(&hang(INDENT, &l, INDENT));
        }
    }
    // next
    o.push_str("\nNext:\n");
    if !st.items.is_empty() {
        o.push_str(&format!(
            "{INDENT}Each failure's timeline, as one web page: {}\n",
            on_dir("hydo report --html", shown)
        ));
    }
    o.push_str(&format!("{INDENT}More runs: {}\n", st.explore_more));
    if stats.is_some() {
        o.push_str(&format!(
            "{INDENT}The cost, the faults drawn and how many runs fit: {}\n",
            on_dir("hydo stats", shown)
        ));
    }
}

/// Numbered steps, each wrapped under its number.
fn numbered(items: &[String], indent: &str) -> String {
    let mut o = String::new();
    for (i, s) in items.iter().enumerate() {
        let num = format!("{indent}{}. ", i + 1);
        let more = " ".repeat(num.chars().count());
        o.push_str(&hang(&num, s, &more));
    }
    o
}

/// The lines of "What hydo saw", each with its mark; a quoted log line under its line, as it
/// is (log lines are never wrapped).
fn seen(lines: &[story::Seen], indent: &str) -> String {
    let mut o = String::new();
    for l in lines {
        let mut w = l.words.clone();
        if let Some(n) = &l.note {
            w.push_str(&format!(" ({n})"));
        }
        if !l.quote.is_empty() {
            w.push(':');
        }
        let first = format!("{indent}{} ", l.mark);
        let more = format!("{indent}  ");
        o.push_str(&hang(&first, &w, &more));
        for q in &l.quote {
            o.push_str(&format!("{indent}    | {q}\n"));
        }
    }
    o
}

/// `hydo report <run dir>` in the terminal: the page's plain part in words. The title, the lead,
/// "When it happens", "Is it a bug?", "What hydo saw" and "See it again", from the page's own
/// story code; `hydo report --details` prints the technical report.
pub fn run(dir: &Path, run: &Run, shown: &str) -> String {
    // Milestone 567 (tentative number): a failure's account comes first; the plain story of the
    // run is one level down, in the web page and `hydo report --details`
    if let Some(a) = super::account::of_run(dir, run, shown) {
        let mut o = super::account::text(&a);
        o.push_str("\nNext:\n");
        o.push_str(&format!(
            "{INDENT}As one web page, with the run's timeline: hydo report --html {}\n",
            quote(shown)
        ));
        o.push_str(&format!(
            "{INDENT}The technical report: hydo report --details {}\n",
            quote(shown)
        ));
        return o;
    }
    let evs = super::events_of(dir, run, &RunFiles::default());
    let notes: Vec<&str> = evs.iter().map(|e| e.text.as_str()).collect();
    let image = run.image.as_ref().map(|i| i.path.as_str());
    let pr = story::project(dir, image, &notes);
    let what = story::what_of(run, &pr);
    let class = story::class_of(run, &pr);
    let sched = Schedule::parse(&run.schedule).ok();
    let failed = run.verdict.kind != "ok";
    let problem = advice::problem(&class, &what, &pr.system, sched.as_ref(), &pr.knobs);
    let mut o = String::new();
    o.push_str(&hang(
        "",
        &if failed {
            problem.title.clone()
        } else {
            format!("{} passed every check in this run", pr.system)
        },
        "",
    ));
    o.push_str(&wrap(&story::lead_words(run, &evs, &what, &pr), ""));
    let recovered = evs.iter().any(|e| e.conversation == "recovery");
    o.push_str("\nWhen it happens:\n");
    o.push_str(&numbered(
        &story::steps(
            &run.schedule,
            &pr,
            Some(story::outcome_line(run, &what, recovered)),
        ),
        INDENT,
    ));
    if failed {
        o.push('\n');
        o.push_str(&wrap(
            &format!(
                "Is it a bug? {}. {} {}",
                problem.attention.words(),
                problem.why,
                problem.todo
            ),
            "",
        ));
    }
    o.push_str("\nWhat hydo saw:\n");
    o.push_str(&seen(&story::seen(run, &evs, &what, &pr), INDENT));
    // Milestone 355: a reaction that never fired, which the run did not test; Milestone 368: a
    // console that the engine cut, whose later records no check saw
    // Milestone 526 (tentative number): a restart that no readiness check judged
    for w in run.warnings.iter().filter(|w| {
        hydo_explore::results::is_unfired_warning(w)
            || hydo_explore::results::is_console_cut_warning(w)
            || hydo_explore::results::is_unjudged_warning(w)
    }) {
        o.push_str(&hang(&format!("{INDENT}! "), w, &format!("{INDENT}  ")));
    }
    o.push('\n');
    let words = story::needs_first_words(&pr, image);
    let words = if failed {
        words
    } else {
        story::of_a_pass(&words)
    };
    o.push_str(&wrap(&words, ""));
    o.push_str(&format!(
        "{INDENT}{}\n",
        story::replay_command(&pr, image, run.engine.as_ref(), &run.schedule)
    ));
    if let Some(f) = story::faults_beside_long_word(&run.schedule) {
        o.push_str(&wrap(&f, INDENT));
    }
    o.push_str("\nNext:\n");
    o.push_str(&format!(
        "{INDENT}As one web page: hydo report --html {}\n",
        quote(shown)
    ));
    if failed {
        let folder = pr.results_rel.clone().unwrap_or_else(|| shown.to_string());
        o.push_str(&format!(
            "{INDENT}Look inside at the moment it failed: hydo inspect start {} --at end\n",
            quote(&folder)
        ));
    }
    o.push_str(&format!(
        "{INDENT}The technical report: hydo report --details {}\n",
        quote(shown)
    ));
    o
}

/// The end of `hydo explore` in a terminal: how many runs failed and in how many ways, and the
/// command that shows them. None when the directory has no exploration.json.
pub fn explore_end(dir: &Path, shown: &str) -> Option<String> {
    let (doc, events) = match hydo_results::read_dir(dir).ok()? {
        hydo_results::Results::Exploration {
            doc: Some(doc),
            events,
            ..
        } => (doc, events),
        _ => return None,
    };
    let st = super::exploration_story(dir, &doc, events.as_ref(), shown);
    let s = &doc.summary;
    let runs = format!(
        "hydo ran your system {} time{}",
        st.total,
        if st.total == 1 { "" } else { "s" }
    );
    // Milestone 531 (tentative number): the failed runs with a working disk first, then those
    // only with a failing disk
    let (mut honest, mut disk) = ((0usize, 0usize), (0usize, 0usize));
    for it in st.items.iter().filter(|it| it.link != "errors") {
        let runs = it.runs.map_or(0, |r| r.0);
        let g = if it.problem.attention == advice::Attention::FailingDisk {
            &mut disk
        } else {
            &mut honest
        };
        g.0 += runs;
        g.1 += 1;
    }
    let ways = |n: usize| {
        if n == 1 {
            "1 way".to_string()
        } else {
            format!("{n} ways")
        }
    };
    let mut first = if s.failures == 0 {
        format!("{runs}: every run passed your checks.")
    } else if disk.1 > 0 && honest.1 > 0 {
        format!(
            "{runs}: {} failed. {} of them failed in {} with a working disk: look at these \
             first. {} failed in {} only with a failing disk, which most systems do not survive.",
            s.failures,
            honest.0,
            ways(honest.1),
            disk.0,
            ways(disk.1)
        )
    } else if disk.1 > 0 {
        format!(
            "{runs}: {} failed{}, each only with a failing disk, which most systems do not \
             survive.{}",
            s.failures,
            if disk.1 == 1 {
                String::new()
            } else {
                format!(" in {}", ways(disk.1))
            },
            if disk.0 as u64 == s.failures {
                " No run with a working disk failed."
            } else {
                ""
            }
        )
    } else {
        format!(
            "{runs}: {} failed{}.",
            s.failures,
            match st.failure_problems {
                1 if s.failures > 1 => ", all in the same way".to_string(),
                0 | 1 => String::new(),
                n => format!(", in {n} different ways"),
            }
        )
    };
    // Milestone 400: the failures of known findings
    if let Some(k) = s.known.filter(|k| *k > 0) {
        first.push_str(&format!(
            " {k} of the failed runs {} known findings, not re-run or shrunk.",
            if k == 1 { "is a run of" } else { "are runs of" }
        ));
    }
    if let Some(r) = replayed(&doc, shown) {
        first.push(' ');
        first.push_str(&r);
    }
    if st.items.len() > st.failure_problems {
        first.push_str(
            " Your services also wrote error lines that your list of known errors does not have.",
        );
    }
    let mut o = wrap(&first, "");
    // Milestone 567 (tentative number): the first problem's account, as `hydo report` shows it
    if let Some(a) = st
        .items
        .iter()
        .filter(|it| it.problem.attention != advice::Attention::FailingDisk)
        .find_map(|it| it.account.as_ref())
    {
        o.push('\n');
        o.push_str(&wrap(&format!("The first problem: {}", a.title), ""));
        o.push_str(&super::account::parts(a, ""));
        o.push('\n');
    }
    let report = on_dir("hydo report", shown);
    o.push_str(&if st.items.is_empty() {
        format!("What held: {report}\n")
    } else {
        format!(
            "See them: {report}   (as one web page: {})\n",
            on_dir("hydo report --html", shown)
        )
    });
    Some(o)
}

/// The words of a run for its guided video (Milestone 399, `hydo report --video`): the same
/// sentences as [`run`] and the web page, so that the video never says what the report does not.
pub struct VideoWords {
    /// The system's name for a sentence.
    pub system: String,
    /// The problem's title (a failed run) or the line of a pass.
    pub title: String,
    /// What happened, in one or two sentences, with backquotes.
    pub lead: String,
    /// The last line of "When it happens", with backquotes.
    pub outcome: String,
    /// The command that runs the schedule again.
    pub replay: String,
    /// Each token of the schedule with its sentence and the step it acts at.
    pub said: Vec<hydo_schedule::describe::Said>,
}

/// [`VideoWords`] of a run directory.
pub fn video_words(dir: &Path, run: &Run) -> VideoWords {
    let evs = super::events_of(dir, run, &RunFiles::default());
    let notes: Vec<&str> = evs.iter().map(|e| e.text.as_str()).collect();
    let image = run.image.as_ref().map(|i| i.path.as_str());
    let pr = story::project(dir, image, &notes);
    let what = story::what_of(run, &pr);
    let class = story::class_of(run, &pr);
    let sched = Schedule::parse(&run.schedule).ok();
    let failed = run.verdict.kind != "ok";
    let problem = advice::problem(&class, &what, &pr.system, sched.as_ref(), &pr.knobs);
    let recovered = evs.iter().any(|e| e.conversation == "recovery");
    VideoWords {
        system: pr.system.clone(),
        title: if failed {
            problem.title.clone()
        } else {
            format!("{} passed every check in this run", pr.system)
        },
        lead: story::lead_words(run, &evs, &what, &pr),
        outcome: story::outcome_line(run, &what, recovered),
        replay: video_replay(image, run),
        said: hydo_schedule::describe::describe_text(&run.schedule, &pr.knobs),
    }
}

/// The replay command of a video: always with its image, named by its folder and file in the
/// project (`hydo-out/<file>` or `.hydo/<file>`), so that the command names no machine's path.
fn video_replay(image: Option<&str>, run: &Run) -> String {
    let mut w = vec!["hydo run".to_string()];
    if run.engine.as_ref().and_then(|e| e.backend.as_deref()) == Some("kvm") {
        w.push("--backend kvm".into());
    }
    if let Some(i) = image {
        let p = Path::new(i);
        let file = p.file_name().map(|f| f.to_string_lossy().to_string());
        let folder = p
            .parent()
            .and_then(Path::file_name)
            .map(|f| f.to_string_lossy().to_string())
            .filter(|f| f == "hydo-out" || f == ".hydo");
        if let Some(f) = file {
            w.push(format!(
                "--image {}",
                quote(&folder.map_or(f.clone(), |d| format!("{d}/{f}")))
            ));
        }
    }
    w.push(format!("\"{}\"", run.schedule));
    w.join(" ")
}
