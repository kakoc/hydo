//! `hydo report --video <run dir> [-o file.mp4] [--captions captions.yaml] [--link URL]`
//! (Milestone 399, docs/design/ui-exploration.md "Guided videos", `hydo guide web-apps`).
//!
//! A guided video of one run of a walk whose image keeps full-size frames
//! (`browser.explore.film: full`): a title line, then the walk's actions on the run's own
//! screenshots, each with a plain caption, the element it acted on boxed and a pointer that moves
//! to the click point, then the fault as a card of its own, the pages after the restart with the
//! failing text boxed and zoomed, and an end card with the replay command.
//!
//! Every app screen of the video is a screenshot that the run took (`screens/full-*.jpg`); the
//! boxes, the pointer and its rings come from the boxes and points the run recorded next to them
//! (`screens/film.jsonl`). The words are those of `hydo report` and its page: the problem's title,
//! the schedule's sentences (`hydo_schedule::describe`) and the check's sentence. A captions file
//! replaces any of them and chooses the shots.
//!
//! The frames are drawn by a page (`video/compose.html`, `video/engine.js`) in this machine's
//! Google Chrome or Chromium, driven over its DevTools pipe, and encoded by ffmpeg. Both are
//! looked for on this machine (`HYDO_CHROME`, `HYDO_FFMPEG`); the Chromium in the Playwright
//! image is a Linux program in an OCI image, which hydo does not run on the host.

use crate::ctx::{die, Ctx};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const COMPOSE: &str = include_str!("video/compose.html");
const ENGINE: &str = include_str!("video/engine.js");
/// The icon of the cards: the brand file for a dark background
/// (`docs/brand/hydo-icon-on-dark.svg`).
const ICON: &str = hydo_explore::brand::ICON_ON_DARK;

/// Frames a second.
const FPS: u32 = 30;
/// The default number of the walk's last lines before the fault that a video shows.
const LAST: usize = 12;
/// The most lines before the fault that a video shows from the first step a fault acts in.
const MOST: usize = 24;
/// The seconds of a shot: the page before an action with the pointer, then the page after it;
/// a line without an element; the failure; a fault's card.
const BEFORE_S: f64 = 2.4;
const AFTER_S: f64 = 1.4;
const HOLD_S: f64 = 4.5;
const PLAIN_S: f64 = 3.0;
const BUG_S: f64 = 8.0;
const CARD_S: f64 = 4.4;
const FADE: f64 = 0.45;

/// One line of the run's filmstrip with a full-size frame.
#[derive(Clone, Debug)]
struct Line {
    /// `<step>.<k>`, or `after.<k>` for a line of the recovery boot (no step).
    id: String,
    step: Option<i64>,
    k: String,
    what: String,
    url: String,
    t: Option<i64>,
    full: String,
    scale: f64,
    iw: f64,
    ih: f64,
    aims: Vec<Value>,
    marks: Vec<Value>,
    notes: Vec<String>,
    failed: bool,
    show: bool,
    scroll_y: Option<f64>,
}

/// The run's filmstrip lines that have a full-size frame in `screens`.
fn lines_of(screens: &Path) -> Vec<Line> {
    let Ok(text) = std::fs::read_to_string(screens.join("film.jsonl")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for l in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else {
            continue;
        };
        let Some(full) = v.get("full").and_then(Value::as_str) else {
            continue;
        };
        if !screens.join(full).is_file() {
            continue;
        }
        let step = v.get("step").and_then(Value::as_i64);
        let k = match v.get("k") {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let scale = v.get("scale").and_then(Value::as_f64).unwrap_or(1.5);
        let vw = v
            .pointer("/viewport/w")
            .and_then(Value::as_f64)
            .unwrap_or(1280.0);
        let vh = v
            .pointer("/viewport/h")
            .and_then(Value::as_f64)
            .unwrap_or(720.0);
        let arr = |k: &str| {
            v.get(k)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        out.push(Line {
            id: format!(
                "{}.{k}",
                step.map_or("after".to_string(), |s| s.to_string())
            ),
            step,
            k,
            what: v.get("what").and_then(Value::as_str).unwrap_or("").into(),
            url: v.get("url").and_then(Value::as_str).unwrap_or("").into(),
            t: v.get("t").and_then(Value::as_i64),
            full: full.into(),
            scale,
            iw: (vw * scale).round(),
            ih: (vh * scale).round(),
            aims: arr("aims"),
            marks: arr("marks"),
            notes: arr("notes")
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            failed: v.get("failed").and_then(Value::as_bool).unwrap_or(false),
            show: v.get("show").is_some(),
            scroll_y: v.pointer("/scroll/y").and_then(Value::as_f64),
        });
    }
    out
}

/// Text for the page's HTML: escaped, with `code` for backquoted words.
fn html(s: &str) -> String {
    let e = s
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut out = String::new();
    let mut inside = false;
    for part in e.split('`') {
        if inside {
            out.push_str(&format!("<code>{part}</code>"));
        } else {
            out.push_str(part);
        }
        inside = !inside;
    }
    out
}

/// A quoted name of a sentence of the walk (`"Create Repository"`) as “Create Repository”.
fn quotes(s: &str) -> String {
    let mut out = String::new();
    let mut open = true;
    for c in s.chars() {
        if c == '"' {
            out.push(if open { '\u{201c}' } else { '\u{201d}' });
            open = !open;
        } else {
            out.push(c);
        }
    }
    out
}

/// The walk's sentence of an action in plain words: `click button "Create Repository"` is
/// “Click “Create Repository””, `fill textbox "Title" with "x" and press Enter` is “Type “x” into
/// “Title”, then press Enter”.
pub fn plain(what: &str) -> String {
    let w = what.trim();
    let (w, tail) = match w.find(": not done") {
        Some(i) => (&w[..i], " (it could not be done)"),
        None => (w, ""),
    };
    let role = r#"(?:button|link|textbox|checkbox|radio|switch|combobox|menuitem|tab|option|searchbox|spinbutton|row|cell|listitem|treeitem|img|heading)\s+"#;
    let rules: Vec<(String, &str)> = vec![
        (
            format!(r#"^click twice {role}?"(.*)"$"#),
            "Click “$1” twice",
        ),
        (
            r#"^click the label of (?:checkbox|radio|switch) "(.*)"$"#.to_string(),
            "Check “$1”",
        ),
        (
            r#"^click (?:checkbox|radio|switch) "(.*)"$"#.into(),
            "Check “$1”",
        ),
        (r#"^click link "(.*)"$"#.into(), "Open the link “$1”"),
        (format!(r#"^click {role}?"(.*)"$"#), "Click “$1”"),
        (
            r#"^fill (?:textbox |searchbox |spinbutton )?"(.*)" with a password$"#.into(),
            "Type the password into “$1”",
        ),
        (
            r#"^fill (?:textbox |searchbox |spinbutton )?"(.*)" with "(.*)" and press Enter$"#
                .into(),
            "Type “$2” into “$1”, then press Enter",
        ),
        (
            format!(
                r#"^fill (?:textbox |searchbox |spinbutton )?"(.*)" with "(.*)" and click {role}?"(.*)"$"#
            ),
            "Type “$2” into “$1”, then click “$3”",
        ),
        (
            r#"^fill (?:textbox |searchbox |spinbutton )?"(.*)" with "(.*)"$"#.into(),
            "Type “$2” into “$1”",
        ),
        (
            r#"^choose option (\d+) of combobox "(.*)"$"#.into(),
            "Choose an option in “$2”",
        ),
        (r#"^choose "(.*)" in "(.*)"$"#.into(), "Choose “$1” in “$2”"),
        (r#"^press (\S+) in "(.*)"$"#.into(), "Press $1 in “$2”"),
        (r#"^go back$"#.into(), "Go back to the page before"),
        (r#"^reload the page$"#.into(), "Load the page again"),
        (
            r#"^open (\S+) after the restart$"#.into(),
            "Open `$1` after the restart",
        ),
        (r#"^open (\S+)$"#.into(), "Open `$1`"),
        (r#"^wait (.*)$"#.into(), "Wait $1"),
        (r#"^sign in again.*$"#.into(), "Sign in again"),
        (
            r#"^look on (\S+) for 1 acknowledged object: 0 not shown$"#.into(),
            "hydo looks on `$1` for the object that the server saved: it is there",
        ),
        (
            r#"^look on (\S+) for 1 acknowledged object: 1 not shown$"#.into(),
            "hydo looks on `$1` for the object that the server saved: it is not there",
        ),
        (
            r#"^look on (\S+) for (\d+) acknowledged objects?: (\d+) not shown$"#.into(),
            "hydo looks on `$1` for the $2 objects that the server saved: $3 not there",
        ),
    ];
    for (re, to) in rules {
        if let Ok(r) = regex::Regex::new(&re) {
            if r.is_match(w) {
                return format!("{}{tail}", unnamed(&r.replace(w, to)));
            }
        }
    }
    let mut c = w.chars();
    let s = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    };
    format!("{}{tail}", unnamed(&quotes(&s)))
}

/// A control without a name in plain words.
fn unnamed(s: &str) -> String {
    s.replace("into “”", "into a field without a name")
        .replace("in “”", "in a list without a name")
        .replace("Click “”", "Click a control without a name")
        .replace("Check “”", "Check a box without a name")
}

/// A check's words for a caption: the first part of a long backquoted text, up to its first
/// `: ` (`refs/heads/main of hydo/demo does not name a commit: warning: ...` keeps the part
/// before the colon).
fn short_code(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for (i, part) in s.split('`').enumerate() {
        if i > 0 {
            out.push('`');
        }
        if inside && part.chars().count() > 70 {
            match part.find(": ").filter(|&k| k >= 20) {
                Some(k) => out.push_str(&part[..k]),
                None => out.push_str(&format!("{}…", part.chars().take(68).collect::<String>())),
            }
        } else {
            out.push_str(part);
        }
        inside = !inside;
    }
    out
}

/// The colour of a fault's token: the brand's meanings (a crash orange, a power cut yellow, a
/// clock jump violet, a network fault blue).
fn colour_of(token: &str) -> &'static str {
    let key = token.split('=').next().unwrap_or("");
    let rest = token.split_once('=').map_or("", |x| x.1);
    match key {
        "C" | "cf" | "L" => "cut",
        "A" if rest.ends_with(":cut") || rest.contains(":powerloss") => "cut",
        "K" | "X" | "A" => "crash",
        "T" => "clock",
        "N" | "O" | "H" | "F" => "net",
        _ => "look",
    }
}

/// The steps a token of the guest part acts in: `@3-4` is step 3, `@5+1` is 5, `T=2:..` is 2.
fn steps_of(token: &str) -> Option<(i64, i64)> {
    let r = regex::Regex::new(r"@(\d+)(?:-(\d+))?").ok()?;
    if let Some(c) = r.captures(token) {
        let a: i64 = c[1].parse().ok()?;
        // `@<from>-<to>`: the steps from `from` up to, not with, `to`
        let b: i64 = c
            .get(2)
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .map_or(a, |b| (b - 1).max(a));
        return Some((a, b));
    }
    let r = regex::Regex::new(r"^T=(\d+):").ok()?;
    let c = r.captures(token)?;
    let a: i64 = c[1].parse().ok()?;
    Some((a, a))
}

/// The power cut of the run, from its log: the step it came before and the guest's clock then
/// (Unix seconds).
fn cut_of(dir: &Path) -> Option<(String, Option<i64>)> {
    let log = std::fs::read_to_string(dir.join("one.log")).ok()?;
    let line = log.lines().find(|l| l.contains("POWER CUT"))?;
    let at = line
        .split("POWER CUT")
        .nth(1)
        .unwrap_or("")
        .split('(')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let clock = log
        .lines()
        .filter(|l| l.starts_with("hydo-explore-acked:"))
        .find_map(|l| {
            l.split_whitespace()
                .find_map(|w| w.strip_prefix("clock="))
                .and_then(|x| x.parse().ok())
        });
    Some((at, clock))
}

/// The captions file: every key optional.
#[derive(Default)]
struct Captions {
    title: Option<String>,
    system: Option<String>,
    lead: Option<String>,
    link: Option<String>,
    end: Option<String>,
    bug: Option<String>,
    fault_big: Option<String>,
    fault_small: Option<String>,
    shots: Option<Vec<String>>,
    steps: BTreeMap<String, String>,
    groups: BTreeMap<String, String>,
}

fn captions_of(path: &str) -> Captions {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("--captions {path}: {e}")));
    let v = hydo_manifest::yaml::parse_yaml(&text, path)
        .unwrap_or_else(|e| die(&format!("--captions {path}: {e}")));
    let known = [
        "title", "system", "lead", "link", "end", "bug", "fault", "shots", "steps", "groups",
    ];
    if let Some(o) = v.as_object() {
        for k in o.keys() {
            if !known.contains(&k.as_str()) {
                die(&format!(
                    "--captions {path}: the key {k} is not one of {}",
                    known.join(", ")
                ));
            }
        }
    } else {
        die(&format!(
            "--captions {path}: a mapping such as {{title: ..., steps: {{0.3: ...}}}}"
        ));
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let map = |k: &str| -> BTreeMap<String, String> {
        v.get(k)
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .map(|(a, b)| {
                        (
                            a.clone(),
                            b.as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| b.to_string()),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    Captions {
        title: s("title"),
        system: s("system"),
        lead: s("lead"),
        link: s("link"),
        end: s("end"),
        bug: s("bug"),
        fault_big: v
            .pointer("/fault/big")
            .and_then(Value::as_str)
            .map(str::to_string),
        fault_small: v
            .pointer("/fault/small")
            .and_then(Value::as_str)
            .map(str::to_string),
        shots: v.get("shots").and_then(Value::as_array).map(|a| {
            a.iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| x.to_string())
                })
                .collect()
        }),
        steps: map("steps"),
        groups: map("groups"),
    }
}

/// The group a line belongs to: its title, in plain words.
fn group_of(l: &Line, system: &str) -> (String, String) {
    match l.step {
        Some(s) if l.k.starts_with("setup-") || l.k == "start" => (
            format!("s{s}"),
            format!("Step {s}: the walk opens {system}"),
        ),
        Some(s) => (format!("w{s}"), format!("Step {s} of the walk")),
        None if l.show => (
            "show".into(),
            format!("After the restart: hydo opens {system}'s pages"),
        ),
        None if l.k.starts_with("setup-") => (
            "sign".into(),
            format!("{system} starts again, and hydo signs in"),
        ),
        None => (
            "check".into(),
            "hydo looks for the saved objects on their pages".into(),
        ),
    }
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

/// The timeline of the video: what `engine.js` draws (`window.TL`).
#[allow(clippy::too_many_arguments)]
fn timeline(
    all: &[Line],
    chosen: &[usize],
    words: &crate::htmlreport::text::VideoWords,
    cap: &Captions,
    cut: Option<&(String, Option<i64>)>,
    fp: &str,
    dir_name: &str,
    hidden: usize,
) -> Value {
    let mut shots: Vec<Value> = Vec::new();
    let mut captions: Vec<Value> = Vec::new();
    let mut darks: Vec<Value> = Vec::new();
    let mut clocks: Vec<Value> = Vec::new();
    let mut chips: Vec<Value> = Vec::new();
    let title_len = cap.title.as_deref().unwrap_or(&words.title).len();
    let t0 = if title_len > 90 { 6.0 } else { 5.2 };
    let mut t = t0;
    // the failing shot: after a restart, the last line that failed or boxes an error or a named
    // text; else the last line chosen
    let bug = chosen
        .iter()
        .rev()
        .copied()
        .find(|&j| all[j].step.is_none() && shows_bad(&all[j]))
        .or_else(|| chosen.last().copied());
    let mut groups: Vec<(String, String, f64, Vec<Value>)> = Vec::new();
    let mut ptr: Option<(f64, f64)> = None;
    let mut cut_done = false;
    // faults that act while steps run (not the cut, which has its card)
    let faults: Vec<(i64, i64, String, &'static str)> = words
        .said
        .iter()
        .filter(|s| s.part == hydo_schedule::describe::Part::Fault)
        .filter(|s| !s.token.starts_with("C=") && !s.token.starts_with("cf="))
        .filter_map(|s| {
            steps_of(&s.token).map(|(a, b)| (a, b, s.sentence.clone(), colour_of(&s.token)))
        })
        .collect();
    for (n, &i) in chosen.iter().enumerate() {
        let l = &all[i];
        // the fault's card between the first boot and the recovery boot
        if l.step.is_none() && !cut_done {
            cut_done = true;
            if let Some((at, clock)) = cut {
                let last_t = chosen[..n]
                    .iter()
                    .rev()
                    .find_map(|&j| all[j].t.filter(|_| all[j].step.is_some()));
                let gap = match (clock, last_t) {
                    (Some(c), Some(lt)) => {
                        let g = (c * 1000 - lt) as f64 / 1000.0;
                        (0.5..3600.0).contains(&g).then_some(g.round())
                    }
                    _ => None,
                };
                if let (Some(g), Some(last)) = (gap, shots.last_mut()) {
                    // the guest's seconds since that screen, counted on its last shot
                    let to = last["to"].as_f64().unwrap_or(t);
                    let from = (to - 3.0).max(last["from"].as_f64().unwrap_or(t));
                    clocks.push(json!({"from": from, "to": to, "v0": 0, "v1": g,
                        "label": "since this screen, in the run's own clock"}));
                }
                let sentence = words
                    .said
                    .iter()
                    .find(|s| {
                        s.token.starts_with("C=")
                            || s.token.starts_with("cf=")
                            || s.token.ends_with(":cut")
                    })
                    .map(|s| s.sentence.clone())
                    .unwrap_or_else(|| format!("hydo cuts the power {at}."));
                let small = cap.fault_small.clone().unwrap_or_else(|| {
                    let mut s = sentence;
                    if let Some(g) = gap {
                        s.push_str(&format!(" It came {g} s after the last screen before it."));
                    }
                    s.push_str(" Only what had reached the disk survives.");
                    s
                });
                darks.push(json!({
                    "from": t, "to": t + CARD_S, "colour": "cut",
                    "big": html(cap.fault_big.as_deref().unwrap_or("\u{26a1} Power cut")),
                    "small": html(&small),
                }));
                captions_push(&mut groups, "cut", &format!("The power goes out {at}"), t);
                t += CARD_S;
                ptr = None;
            }
        }
        let (gkey, gtitle) = group_of(l, &words.system);
        // a group that the captions file names goes on over the lines of its step or boot, until
        // the file names another
        let boot = l.step.map_or("after".to_string(), |x| x.to_string());
        let custom_key = format!("custom {boot}");
        if let Some(title) = cap.groups.get(&l.id) {
            captions_push(&mut groups, &custom_key, title, t);
        } else if groups.last().map(|g| g.0.as_str()) != Some(gkey.as_str())
            && groups.last().map(|g| g.0.as_str()) != Some(custom_key.as_str())
        {
            captions_push(&mut groups, &gkey, &gtitle, t);
        }
        let sub = cap
            .steps
            .get(&l.id)
            .cloned()
            .unwrap_or_else(|| plain(&l.what));
        let is_bug = Some(i) == bug;
        // the last screen before the power cut stays while the clock counts the guest's seconds
        let before_cut = cut.is_some()
            && l.step.is_some()
            && chosen.get(n + 1).is_some_and(|&j| all[j].step.is_none());
        let after_s = if before_cut { HOLD_S } else { AFTER_S };
        let plain_s = if before_cut { HOLD_S } else { PLAIN_S };
        let s = l.scale;
        // the action's elements, on the page before it
        let element_aims: Vec<&Value> = l
            .aims
            .iter()
            .filter(|a| a.get("box").is_some_and(Value::is_object))
            .collect();
        let start = t;
        if !element_aims.is_empty() && !is_bug {
            let before_file = element_aims[0]
                .get("before")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    i.checked_sub(1)
                        .map(|p| all[p].full.clone())
                        .filter(|_| i > 0 && all[i - 1].step == l.step)
                })
                .unwrap_or_else(|| l.full.clone());
            // the page before the action is the page after the line before
            let before_url = i
                .checked_sub(1)
                .filter(|p| all[*p].step == l.step)
                .map_or_else(|| l.url.clone(), |p| all[p].url.clone());
            let mut pointer = Vec::new();
            let mut clicks = Vec::new();
            let mut boxes = Vec::new();
            let (mut px, mut py) = ptr.unwrap_or((l.iw * 0.62, l.ih * 0.72));
            let mut lt = 0.25;
            pointer.push(json!({"t": lt, "x": px, "y": py}));
            for a in &element_aims {
                let b = &a["box"];
                let (x, y, w, h) = (
                    num(b, "x").unwrap_or(0.0) * s,
                    num(b, "y").unwrap_or(0.0) * s,
                    num(b, "w").unwrap_or(0.0) * s,
                    num(b, "h").unwrap_or(0.0) * s,
                );
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                boxes.push(json!({"x": x, "y": y, "w": w, "h": h, "from": lt + 0.3, "to": 99, "kind": "look", "spot": 0.22}));
                pointer.push(json!({"t": lt + 1.0, "x": cx, "y": cy}));
                clicks.push(json!({"t": lt + 1.25, "x": cx, "y": cy}));
                if let Some(to) = a.get("to") {
                    let (tx, ty) = (
                        num(to, "x").unwrap_or(0.0) * s,
                        num(to, "y").unwrap_or(0.0) * s,
                    );
                    pointer.push(json!({"t": lt + 2.0, "x": tx, "y": ty}));
                    px = tx;
                    py = ty;
                } else {
                    px = cx;
                    py = cy;
                }
                lt += 1.45;
            }
            let dur = BEFORE_S.max(lt + 0.6);
            shots.push(json!({"img": before_file, "url": before_url, "iw": l.iw, "ih": l.ih, "from": t, "to": t + dur + FADE,
                "fade": FADE, "pointer": pointer, "clicks": clicks, "boxes": boxes}));
            t += dur;
            ptr = Some((px, py));
            let after_boxes: Vec<Value> = element_aims
                .iter()
                .map(|a| {
                    let b = &a["box"];
                    json!({"x": num(b, "x").unwrap_or(0.0) * s, "y": num(b, "y").unwrap_or(0.0) * s,
                        "w": num(b, "w").unwrap_or(0.0) * s, "h": num(b, "h").unwrap_or(0.0) * s,
                        "from": 0, "to": after_s - 0.2, "kind": "look"})
                })
                .collect();
            let mut boxes: Vec<Value> = element_aims
                .iter()
                .zip(after_boxes)
                .filter(|(a, _)| box_after(l, a))
                .map(|(_, b)| b)
                .collect();
            boxes.extend(mark_boxes(l, false));
            shots.push(json!({"img": l.full, "url": l.url, "iw": l.iw, "ih": l.ih, "from": t, "to": t + after_s + FADE,
                "fade": FADE, "pointer": [{"t": 0, "x": px, "y": py}], "boxes": boxes}));
            t += after_s;
        } else if is_bug {
            // the failure: the page, then a zoom onto what it shows wrong, held
            let marks = mark_boxes(l, true);
            let mut shot = json!({"img": l.full, "url": l.url, "iw": l.iw, "ih": l.ih, "from": t, "to": t + BUG_S + FADE, "fade": FADE,
                "boxes": marks.clone()});
            if let Some((x0, y0, x1, y1)) = union(&marks) {
                let (fx, fy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let z = (l.iw / ((x1 - x0) * 1.6).max(1.0))
                    .min(l.ih / ((y1 - y0) * 2.2).max(1.0))
                    .clamp(1.0, 1.6);
                shot["cam"] = json!([
                    {"t": 0, "z": 1, "fx": l.iw / 2.0, "fy": l.ih / 2.0},
                    {"t": 1.6, "z": 1, "fx": l.iw / 2.0, "fy": l.ih / 2.0},
                    {"t": 3.0, "z": z, "fx": fx, "fy": fy},
                    {"t": BUG_S + FADE, "z": z, "fx": fx, "fy": fy},
                ]);
            }
            shots.push(shot);
            t += BUG_S;
        } else {
            shots.push(json!({"img": l.full, "url": l.url, "iw": l.iw, "ih": l.ih, "from": t, "to": t + plain_s + FADE,
                "fade": FADE, "boxes": mark_boxes(l, false)}));
            t += plain_s;
            ptr = None;
        }
        // a fault that acts in this step, named on the window
        if let Some(st) = l.step {
            for (a, b, sentence, colour) in &faults {
                if (*a..=*b).contains(&st) {
                    chips.push(
                        json!({"from": start, "to": t, "colour": colour, "html": html(sentence)}),
                    );
                }
            }
        }
        let mut subs: Vec<Value> = Vec::new();
        if is_bug {
            let words_bug = cap
                .bug
                .clone()
                .unwrap_or_else(|| short_code(&words.outcome));
            subs.push(json!({"from": start, "to": start + 2.6, "html": html(&sub)}));
            subs.push(json!({"from": start + 2.6, "to": t, "html": html(&words_bug), "bad": true}));
        } else if let Some(note) = l.notes.iter().find(|n| !n.starts_with("error shown:")) {
            subs.push(json!({"from": start, "to": start + (t - start) * 0.5, "html": html(&sub)}));
            subs.push(json!({"from": start + (t - start) * 0.5, "to": t, "html": html(&format!("The page reported: {note}")), "bad": true}));
        } else {
            subs.push(json!({"from": start, "to": t, "html": html(&sub)}));
        }
        if let Some(g) = groups.last_mut() {
            g.3.extend(subs);
        }
    }
    let end_from = t + 0.1;
    // the captions of the groups, numbered
    let mut nn = 0;
    for (gi, (key, title, from, subs)) in groups.iter().enumerate() {
        let to = groups.get(gi + 1).map_or(t, |g| g.2);
        let n = if key == "cut" {
            String::new()
        } else {
            nn += 1;
            nn.to_string()
        };
        captions.push(json!({"from": from, "to": to, "n": n, "step": html(title), "subs": subs}));
    }
    let icon = "<img src=\"icon.svg\" alt=\"\">";
    let title_html = html(cap.title.as_deref().unwrap_or(&words.title));
    let lead = cap.lead.clone().unwrap_or_else(|| words.lead.clone());
    let more = if hidden > 0 {
        format!(" The run took {hidden} more actions before these; <code>hydo report --html</code> shows each of them.")
    } else {
        String::new()
    };
    let title_card = format!(
        "<div class=\"brand\">{icon}hydo <span>&middot; {}</span></div><h1>{title_html}</h1><p>{} Every app screen in this video is a screenshot of this one run.{more}</p>",
        html(&words.system),
        html(&lead)
    );
    let link = cap
        .link
        .as_ref()
        .map(|l| format!("<br>Reported as <b>{}</b>", html(l)))
        .unwrap_or_default();
    let end_note = cap
        .end
        .as_ref()
        .map(|e| format!("<br>{}", html(e)))
        .unwrap_or_default();
    let end_card = format!(
        "<div class=\"brand\">{icon}hydo</div><h1>Replay this run, bit for bit</h1><p>This command runs the same schedule on the same image again, and gives the same fingerprint:</p>\
         <div class=\"cmd\"><span class=\"ps\">$</span>{}</div><div class=\"meta\">This run: <b>fp={}</b> in <code>{}</code>{link}{end_note}</div>",
        html(&words.replay),
        html(fp),
        html(dir_name)
    );
    json!({
        "fps": FPS,
        "duration": ((end_from + 6.5) * 10.0).ceil() / 10.0,
        "window": {"from": t0 - 0.4, "to": end_from},
        "shots": shots,
        "captions": captions,
        "darks": darks,
        "clocks": clocks,
        "chips": chips,
        "cards": [
            {"id": "title", "from": 0, "to": t0 - 0.1, "html": title_card},
            {"id": "end", "from": end_from, "to": 1e9, "html": end_card},
        ],
    })
}

fn captions_push(
    groups: &mut Vec<(String, String, f64, Vec<Value>)>,
    key: &str,
    title: &str,
    t: f64,
) {
    groups.push((key.to_string(), title.to_string(), t, Vec::new()));
}

/// The element's box still fits the page after the action: a fill on a page that kept its place
/// (a click often opens another page, or moves this one).
fn box_after(l: &Line, aim: &Value) -> bool {
    let kind = aim.get("kind").and_then(Value::as_str).unwrap_or("");
    ["fill", "type", "pressSequentially", "selectOption"].contains(&kind)
        && aim.pointer("/scroll/y").and_then(Value::as_f64) == l.scroll_y
}

/// The boxes of the watched error and busy elements, and of the texts a pass named, in image
/// pixels; on the failing shot in the colour of a broken promise, with the rest dimmed.
fn mark_boxes(l: &Line, bug: bool) -> Vec<Value> {
    l.marks
        .iter()
        .filter_map(|m| {
            let (x, y, w, h) = (num(m, "x")?, num(m, "y")?, num(m, "w")?, num(m, "h")?);
            let s = l.scale;
            let colour = if bug { "bad" } else { "look" };
            Some(json!({"x": x * s, "y": y * s, "w": w * s, "h": h * s, "from": if bug { 1.0 } else { 0.4 }, "to": 99,
                "kind": colour, "spot": if bug { 0.5 } else { 0.0 }}))
        })
        .collect()
}

fn union(boxes: &[Value]) -> Option<(f64, f64, f64, f64)> {
    let mut u: Option<(f64, f64, f64, f64)> = None;
    for b in boxes {
        let (x, y, w, h) = (num(b, "x")?, num(b, "y")?, num(b, "w")?, num(b, "h")?);
        u = Some(match u {
            None => (x, y, x + w, y + h),
            Some((a, b0, c, d)) => (a.min(x), b0.min(y), c.max(x + w), d.max(y + h)),
        });
    }
    u
}

/// A line that shows the failure: it failed (the read-back check did not find an object), or it
/// boxes an error element or a text that `show` named.
fn shows_bad(l: &Line) -> bool {
    l.failed
        || l.marks.iter().any(|m| {
            matches!(
                m.get("kind").and_then(Value::as_str),
                Some("alert" | "text")
            )
        })
}

/// The lines after the restart a video shows: the first sign-in's steps on an element, and, when a
/// line shows the failure, only the lines that show it and the pass's pages; else every line but
/// the openings, whose frame the next line shows.
fn after_lines(all: &[Line], after: &[usize]) -> Vec<usize> {
    let bad = after.iter().any(|&i| shows_bad(&all[i]));
    let mut keep = Vec::new();
    let mut first_sign_in = true;
    for &i in after {
        let l = &all[i];
        if l.k.starts_with("setup-") {
            let element = l
                .aims
                .iter()
                .any(|a| a.get("box").is_some_and(Value::is_object));
            if element && first_sign_in {
                keep.push(i);
            }
            continue;
        }
        first_sign_in = false;
        if !bad || l.show || shows_bad(l) {
            keep.push(i);
        }
    }
    keep
}

/// The lines a video shows: the captions file's `shots:`, else the step that the verdict names,
/// else the walk's last [`LAST`] lines before the fault; then every line after the restart. The
/// count of the earlier lines it leaves out.
fn choose(
    all: &[Line],
    cap: &Captions,
    verdict: &str,
    fault_from: Option<i64>,
) -> (Vec<usize>, usize) {
    if let Some(ids) = &cap.shots {
        let mut out = Vec::new();
        for id in ids {
            match all.iter().position(|l| &l.id == id) {
                Some(i) => out.push(i),
                None => die(&format!(
                    "--captions: shots: the run's filmstrip has no line {id} with a full-size frame (its lines are {})",
                    all.iter().map(|l| l.id.as_str()).collect::<Vec<_>>().join(", ")
                )),
            }
        }
        return (out, 0);
    }
    let first: Vec<usize> = (0..all.len()).filter(|&i| all[i].step.is_some()).collect();
    let after: Vec<usize> = (0..all.len()).filter(|&i| all[i].step.is_none()).collect();
    let named = regex::Regex::new(r"walk step (\d+)")
        .ok()
        .and_then(|r| r.captures(verdict).and_then(|c| c[1].parse::<i64>().ok()));
    let mut pick: Vec<usize> = match named {
        Some(s) if first.iter().any(|&i| all[i].step == Some(s)) => first
            .iter()
            .copied()
            .filter(|&i| all[i].step == Some(s))
            .collect(),
        // from the first step that a fault acts in, at most the last MOST lines; else the last
        // LAST lines
        _ => {
            let from = fault_from
                .and_then(|a| {
                    first
                        .iter()
                        .position(|&i| all[i].step.is_some_and(|s| s >= a))
                })
                .map_or(first.len().saturating_sub(LAST), |p| {
                    p.max(first.len().saturating_sub(MOST))
                });
            first[from..].to_vec()
        }
    };
    let hidden = first.len() - pick.len();
    // a line whose frame is the line before's, with no action of its own, adds nothing
    pick.dedup_by(|b, a| all[*b].full == all[*a].full && all[*b].aims.is_empty());
    pick.extend(after_lines(all, &after));
    (pick, hidden)
}

// ------------------------------------------------------------------ the programs

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn chrome(ctx: &Ctx) -> PathBuf {
    if let Some(p) = &ctx.config.cli.chrome {
        if p.is_file() {
            return p.clone();
        }
        die(&format!("HYDO_CHROME={}: no such program", p.display()));
    }
    let mac = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
    ];
    for m in mac {
        if Path::new(m).is_file() {
            return PathBuf::from(m);
        }
    }
    for n in [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "chrome",
    ] {
        if let Some(p) = on_path(n) {
            return p;
        }
    }
    die("hydo report --video needs Google Chrome or Chromium to draw the video's frames, and none was found on this machine; install one, or set HYDO_CHROME to its program")
}

fn ffmpeg(ctx: &Ctx) -> PathBuf {
    if let Some(p) = &ctx.config.cli.ffmpeg {
        if p.is_file() {
            return p.clone();
        }
        die(&format!("HYDO_FFMPEG={}: no such program", p.display()));
    }
    on_path("ffmpeg").unwrap_or_else(|| {
        die("hydo report --video needs ffmpeg to encode the video, and it is not on PATH; install it (brew install ffmpeg, or apt install ffmpeg), or set HYDO_FFMPEG to its program")
    })
}

/// Chrome without a window, driven over its DevTools pipe (`--remote-debugging-pipe`: it reads
/// commands on its descriptor 3 and writes answers on 4, each a JSON text ended by a NUL).
struct Browser {
    child: std::process::Child,
    tx: std::io::PipeWriter,
    rx: BufReader<std::io::PipeReader>,
    id: u64,
    session: Option<String>,
}

impl Browser {
    fn start(program: &Path, profile: &Path) -> Result<Browser, String> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        let (cmd_r, cmd_w) = std::io::pipe().map_err(|e| e.to_string())?;
        let (resp_r, resp_w) = std::io::pipe().map_err(|e| e.to_string())?;
        let (a, b) = (cmd_r.as_raw_fd(), resp_w.as_raw_fd());
        let mut c = std::process::Command::new(program);
        c.args([
            "--headless=new",
            "--remote-debugging-pipe",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu",
            "--hide-scrollbars",
            "--mute-audio",
            "--disable-extensions",
            "--disable-background-networking",
            "--force-device-scale-factor=1",
            "--window-size=1920,1080",
            "--allow-file-access-from-files",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
        // SAFETY: only async-signal-safe calls (fcntl, dup2, close) between fork and exec
        unsafe {
            c.pre_exec(move || {
                let x = libc::fcntl(a, libc::F_DUPFD, 10);
                let y = libc::fcntl(b, libc::F_DUPFD, 10);
                if x < 0 || y < 0 || libc::dup2(x, 3) < 0 || libc::dup2(y, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(x);
                libc::close(y);
                Ok(())
            });
        }
        let child = c
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        drop(cmd_r);
        drop(resp_w);
        let mut br = Browser {
            child,
            tx: cmd_w,
            rx: BufReader::new(resp_r),
            id: 0,
            session: None,
        };
        let targets = br.call("Target.getTargets", json!({}))?;
        let page = targets["targetInfos"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["type"] == "page"))
            .and_then(|t| t["targetId"].as_str())
            .map(str::to_string);
        let target = match page {
            Some(p) => p,
            None => br.call("Target.createTarget", json!({"url": "about:blank"}))?["targetId"]
                .as_str()
                .unwrap_or("")
                .to_string(),
        };
        let s = br.call(
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
        )?;
        br.session = s["sessionId"].as_str().map(str::to_string);
        Ok(br)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.id += 1;
        let mut msg = json!({"id": self.id, "method": method, "params": params});
        if let Some(s) = &self.session {
            msg["sessionId"] = json!(s);
        }
        let mut bytes = msg.to_string().into_bytes();
        bytes.push(0);
        self.tx
            .write_all(&bytes)
            .map_err(|e| format!("the browser stopped: {e}"))?;
        loop {
            let mut buf = Vec::new();
            let n = self
                .rx
                .read_until(0, &mut buf)
                .map_err(|e| format!("the browser stopped: {e}"))?;
            if n == 0 {
                return Err("the browser stopped".into());
            }
            buf.pop();
            let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
                continue;
            };
            if v.get("id").and_then(Value::as_u64) == Some(self.id) {
                if let Some(e) = v.get("error") {
                    return Err(format!("{method}: {e}"));
                }
                return Ok(v.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    fn eval(&mut self, expr: &str) -> Result<Value, String> {
        let r = self.call(
            "Runtime.evaluate",
            json!({"expression": expr, "awaitPromise": true, "returnByValue": true}),
        )?;
        if let Some(e) = r.get("exceptionDetails") {
            return Err(format!("{expr}: {e}"));
        }
        Ok(r["result"]["value"].clone())
    }

    fn png(&mut self) -> Result<Vec<u8>, String> {
        let r = self.call("Page.captureScreenshot", json!({"format": "png"}))?;
        base64(r["data"].as_str().unwrap_or(""))
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn base64(s: &str) -> Result<Vec<u8>, String> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else {
            continue;
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if out.is_empty() && !s.is_empty() {
        return Err("a screenshot without bytes".into());
    }
    Ok(out)
}

// ------------------------------------------------------------------ the command

fn usage() -> ! {
    die("usage: hydo report --video <run dir> [-o <file.mp4>] [--captions <captions.yaml>] [--link <URL>] [--still <seconds>:<file.png>]...")
}

pub fn cmd(ctx: &Ctx, argv: &[String]) -> i32 {
    let mut dir: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut captions: Option<String> = None;
    let mut link: Option<String> = None;
    let mut stills: Vec<(f64, PathBuf)> = Vec::new();
    let mut keep = false;
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        let mut val = || {
            i += 1;
            argv.get(i).cloned().unwrap_or_else(|| usage())
        };
        match a {
            "--video" => {}
            "-o" | "--out" => out = Some(PathBuf::from(val())),
            "--captions" => captions = Some(val()),
            "--link" => link = Some(val()),
            "--keep-pages" => keep = true,
            "--still" => {
                let v = val();
                let (t, f) = v.split_once(':').unwrap_or_else(|| usage());
                stills.push((t.parse().unwrap_or_else(|_| usage()), PathBuf::from(f)));
            }
            x if x.starts_with('-') => usage(),
            x => {
                if dir.replace(x.to_string()).is_some() {
                    usage()
                }
            }
        }
        i += 1;
    }
    let dir = dir.unwrap_or_else(|| usage());
    let d = Path::new(&dir);
    let run = match hydo_results::read_dir(d) {
        Ok(hydo_results::Results::Run { run, .. }) => run,
        Ok(_) => die(&format!("hydo report --video takes the folder of one run (hydo run --out), and {dir} is an exploration; run its problem's command into a folder first")),
        Err(e) => die(&format!("no run in {dir}: {e}")),
    };
    let screens = d.join("screens");
    let all = lines_of(&screens);
    if all.is_empty() {
        die(&format!(
            "the run in {dir} has no full-size frames: hydo report --video needs a walk whose image was built with browser.explore.film: full (its filmstrip keeps only small frames otherwise)"
        ));
    }
    let mut cap = captions.as_deref().map(captions_of).unwrap_or_default();
    if link.is_some() {
        cap.link = link;
    }
    // the programs, before any work
    let chrome = chrome(ctx);
    let ffmpeg = if stills.is_empty() || out.is_some() {
        Some(ffmpeg(ctx))
    } else {
        None
    };
    let mut words = crate::htmlreport::text::video_words(d, &run);
    // a variant of an example for its video (`<name>-video`) names the system without the suffix
    let named = match &cap.system {
        Some(x) => x.clone(),
        None => words
            .system
            .strip_suffix("-video")
            .unwrap_or(&words.system)
            .to_string(),
    };
    for w in [&mut words.title, &mut words.lead, &mut words.outcome] {
        *w = w.replace(&words.system, &named);
    }
    words.system = named;
    let fault_from = words
        .said
        .iter()
        .filter(|s| s.part == hydo_schedule::describe::Part::Fault)
        .filter_map(|s| steps_of(&s.token).map(|(a, _)| a))
        .min();
    let (chosen, hidden) = choose(&all, &cap, &run.verdict.text, fault_from);
    let cut = cut_of(d);
    let dir_name = d
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| dir.clone());
    let tl = timeline(
        &all,
        &chosen,
        &words,
        &cap,
        cut.as_ref(),
        &run.fingerprints.fp,
        &dir_name,
        hidden,
    );
    // the page and its screenshots in a folder of their own
    let work = std::env::temp_dir().join(format!("hydo-video-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap_or_else(|e| die(&format!("{}: {e}", work.display())));
    let write = |name: &str, body: &str| {
        std::fs::write(work.join(name), body)
            .unwrap_or_else(|e| die(&format!("{}: {e}", work.join(name).display())))
    };
    write("compose.html", &hydo_explore::brand::fill(COMPOSE));
    write("engine.js", ENGINE);
    write("icon.svg", ICON);
    write(
        "timeline.js",
        &format!("// written by hydo report --video from {dir}\nwindow.TL = {tl};\n"),
    );
    let mut used: Vec<String> = tl["shots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["img"].as_str().map(str::to_string))
        .collect();
    used.sort();
    used.dedup();
    for f in &used {
        if let Err(e) = std::fs::copy(screens.join(f), work.join(f)) {
            die(&format!("{}: {e}", screens.join(f).display()));
        }
    }
    let r = render(
        &chrome,
        ffmpeg.as_deref(),
        &work,
        &tl,
        out.as_deref()
            .map_or_else(
                || (stills.is_empty()).then(|| d.join("video.mp4")),
                |o| Some(o.to_path_buf()),
            )
            .as_deref(),
        &stills,
        &run,
        &used,
        &dir_name,
    );
    if keep {
        eprintln!("hydo: the video's page is in {}", work.display());
    } else {
        let _ = std::fs::remove_dir_all(&work);
    }
    match r {
        Ok(msg) => {
            println!("{msg}");
            0
        }
        Err(e) => die(&e),
    }
}

#[allow(clippy::too_many_arguments)]
fn render(
    chrome: &Path,
    ffmpeg: Option<&Path>,
    work: &Path,
    tl: &Value,
    out: Option<&Path>,
    stills: &[(f64, PathBuf)],
    run: &hydo_results::Run,
    used: &[String],
    dir_name: &str,
) -> Result<String, String> {
    let mut b = Browser::start(chrome, &work.join("profile"))
        .map_err(|e| format!("could not start {}: {e}", chrome.display()))?;
    b.call("Page.enable", json!({}))?;
    b.call(
        "Emulation.setDeviceMetricsOverride",
        json!({"width": 1920, "height": 1080, "deviceScaleFactor": 1, "mobile": false}),
    )?;
    let url = format!("file://{}", work.join("compose.html").display());
    b.call("Page.navigate", json!({"url": url}))?;
    let t0 = std::time::Instant::now();
    loop {
        if b.eval("document.readyState === 'complete' && window.__ready === true")
            .ok()
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            break;
        }
        if t0.elapsed().as_secs() > 60 {
            return Err("the video's page did not load in 60 s".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let mut said = Vec::new();
    for (t, f) in stills {
        b.eval(&format!("render({t}).then(() => 1)"))?;
        let png = b.png()?;
        std::fs::write(f, png).map_err(|e| format!("{}: {e}", f.display()))?;
        said.push(format!("hydo: wrote the frame at {t} s to {}", f.display()));
    }
    let Some(out) = out else {
        return Ok(said.join("\n"));
    };
    let ffmpeg = ffmpeg.ok_or("no ffmpeg")?;
    let fps = tl["fps"].as_u64().unwrap_or(FPS as u64);
    let duration = tl["duration"].as_f64().unwrap_or(10.0);
    let frames = (duration * fps as f64).round() as u64;
    // the note in the file: which run, and what is drawn over its screenshots
    let note = format!(
        "hydo report --video of the run {} (schedule: {}; fp={}). Every app screen is one of the run's screenshots ({}); drawn over them: the title and end cards, the captions, the window frame and address bar, the pointer and its rings, the boxes, the dimming, the zooms, the fault card and the clock.",
        run.tag.as_deref().filter(|t| !t.is_empty()).unwrap_or(dir_name),
        run.schedule,
        run.fingerprints.fp,
        used.join(", ")
    );
    let mut ff = std::process::Command::new(ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "image2pipe",
            "-framerate",
        ])
        .arg(fps.to_string())
        .args([
            "-c:v",
            "png",
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-preset",
            "slow",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-profile:v",
            "high",
            "-movflags",
            "+faststart",
            "-metadata",
        ])
        .arg(format!("comment={note}"))
        .arg("-r")
        .arg(fps.to_string())
        .arg(out)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{}: {e}", ffmpeg.display()))?;
    {
        let mut stdin = ff.stdin.take().ok_or("ffmpeg's input")?;
        for f in 0..frames {
            let t = f as f64 / fps as f64;
            b.eval(&format!("render({t}).then(() => 1)"))?;
            let png = b.png()?;
            stdin
                .write_all(&png)
                .map_err(|e| format!("ffmpeg stopped: {e}"))?;
            if f % (fps * 10) == 0 && f > 0 {
                eprintln!("hydo: video: {:.0} of {:.0} s", t, duration);
            }
        }
    }
    let st = ff.wait().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err(format!("ffmpeg ended with {st}"));
    }
    said.push(format!(
        "hydo: wrote {} ({duration:.1} s, 1920 by 1080, {} shots of the run's own screenshots)",
        out.display(),
        tl["shots"].as_array().map_or(0, Vec::len)
    ));
    Ok(said.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_walk_s_sentences_in_plain_words() {
        assert_eq!(
            plain("click button \"Create Repository\""),
            "Click “Create Repository”"
        );
        assert_eq!(plain("click link \"demo\""), "Open the link “demo”");
        assert_eq!(
            plain("click the label of checkbox \"Initialize Repository\""),
            "Check “Initialize Repository”"
        );
        assert_eq!(
            plain("fill \"Username\" with \"hydo\""),
            "Type “hydo” into “Username”"
        );
        assert_eq!(
            plain("fill \"Password\" with a password"),
            "Type the password into “Password”"
        );
        assert_eq!(
            plain("fill textbox \"Title\" with \"x\" and click button \"Save\""),
            "Type “x” into “Title”, then click “Save”"
        );
        assert_eq!(
            plain("open /hydo/demo after the restart"),
            "Open `/hydo/demo` after the restart"
        );
        assert_eq!(plain("go back"), "Go back to the page before");
        assert_eq!(
            plain("click button \"Add\": not done (timeout)"),
            "Click “Add” (it could not be done)"
        );
        assert_eq!(plain("something new"), "Something new");
        assert_eq!(
            plain("click combobox \"\""),
            "Click a control without a name"
        );
        assert_eq!(
            short_code("After the restart, your check finds `refs/heads/main of hydo/demo does not name a commit: warning: ignoring broken ref refs/heads/main`."),
            "After the restart, your check finds `refs/heads/main of hydo/demo does not name a commit`."
        );
    }

    #[test]
    fn faults_keep_their_colours_and_steps() {
        assert_eq!(colour_of("C=1"), "cut");
        assert_eq!(colour_of("K=redis@3+1"), "crash");
        assert_eq!(colour_of("T=2:-3600"), "clock");
        assert_eq!(colour_of("H=api.place_order@0-1:drop"), "net");
        assert_eq!(steps_of("H=api.place_order@0-1:drop"), Some((0, 0)));
        assert_eq!(steps_of("H=api.place_order@2-4:drop"), Some((2, 3)));
        assert_eq!(steps_of("K=redis@3+1"), Some((3, 3)));
        assert_eq!(steps_of("T=2:-3600"), Some((2, 2)));
        assert_eq!(steps_of("C=1"), None);
    }

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aHlkbw==").unwrap(), b"hydo");
        assert_eq!(base64("aHlkbyE").unwrap(), b"hydo!");
    }

    #[test]
    fn backquotes_become_code() {
        assert_eq!(html("a `b<c>` d"), "a <code>b&lt;c&gt;</code> d");
    }

    /// A filmstrip of one step and the recovery boot: the default shots are the step's lines and
    /// the pages after the restart, a click's pointer and ring land on the centre of the box the
    /// run recorded, scaled to the frame's pixels, and the cut gets its card between the boots.
    #[test]
    fn a_filmstrip_gives_shots_from_its_own_boxes() {
        let d = std::env::temp_dir().join(format!("hydo-video-test-{}", std::process::id()));
        let screens = d.join("screens");
        std::fs::create_dir_all(&screens).unwrap();
        let mut film = String::new();
        for (step, k, what, aims) in [
            ("0", "\"setup-1\"", "open /new", "[{\"kind\":\"goto\",\"url\":\"/new\"}]"),
            ("0", "\"setup-2\"", "click \\\"Create\\\"", "[{\"kind\":\"click\",\"box\":{\"x\":100,\"y\":200,\"w\":40,\"h\":20},\"point\":{\"x\":120,\"y\":210},\"scroll\":{\"x\":0,\"y\":0}}]"),
            ("null", "\"show-1\"", "open /demo after the restart", "[]"),
        ] {
            let n = film.lines().count() + 1;
            let f = format!("full-{n}.jpg");
            std::fs::write(screens.join(&f), b"x").unwrap();
            film.push_str(&format!(
                "{{\"step\":{step},\"k\":{k},\"what\":\"{what}\",\"url\":\"/x\",\"t\":{},\"full\":\"{f}\",\"scale\":1.5,\"viewport\":{{\"w\":1280,\"h\":720}},\"aims\":{aims},\"marks\":[{{\"kind\":\"alert\",\"x\":10,\"y\":20,\"w\":300,\"h\":40,\"text\":\"cannot be read\"}}],\"show\":\"x\"}}\n",
                1_000_000 + n as i64 * 1000
            ));
        }
        std::fs::write(screens.join("film.jsonl"), &film).unwrap();
        let all = lines_of(&screens);
        assert_eq!(
            all.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
            ["0.setup-1", "0.setup-2", "after.show-1"]
        );
        let (chosen, hidden) = choose(&all, &Captions::default(), "", None);
        assert_eq!((chosen.len(), hidden), (3, 0));
        let words = crate::htmlreport::text::VideoWords {
            system: "Gitea".into(),
            title: "t".into(),
            lead: "l".into(),
            outcome: "o".into(),
            replay: "hydo run".into(),
            said: Vec::new(),
        };
        let tl = timeline(
            &all,
            &chosen,
            &words,
            &Captions::default(),
            Some(&("before step 1".into(), Some(1_010))),
            "f",
            "r",
            0,
        );
        let shots = tl["shots"].as_array().unwrap();
        // the click: the page before it (the line before's frame), then the page after it
        let click = shots
            .iter()
            .find(|s| s["clicks"].as_array().is_some_and(|c| !c.is_empty()))
            .unwrap();
        assert_eq!(click["img"], "full-1.jpg");
        assert_eq!(click["clicks"][0]["x"], json!(180.0));
        assert_eq!(click["clicks"][0]["y"], json!(315.0));
        assert_eq!(tl["darks"].as_array().unwrap().len(), 1);
        // the last line is the failure: its alert boxed in the colour of a broken promise, zoomed
        let bug = shots.last().unwrap();
        assert_eq!(bug["img"], "full-3.jpg");
        assert_eq!(bug["boxes"][0]["kind"], "bad");
        assert!(bug["cam"].is_array());
        let _ = std::fs::remove_dir_all(&d);
    }
}
