//! `hydo onboard [DIR] [--compose FILE] [--agent NAME ...] [--no-skill] [--no-resolve]` (Milestone
//! 229; `--compose` and the list of other Compose files since Milestone 231): the one
//! command that starts onboarding a repository. It says what it found (a Compose file and its
//! services, Dockerfiles, the main language by files, an existing hydo/ folder), starts the
//! folder (`hydo compose` when there is a Compose file, else `hydo init`; an existing hydo/ folder
//! is never touched), installs the onboarding skill for the AI tools it finds, and prints the one
//! next step. Without an AI tool the next step is the three parts a person fills in.
//!
//! An AI tool is found by its folder in the repository (`.claude/`, `.codex/`, `.cursor/`,
//! `.gemini/`, `.github/copilot-instructions.md`) or its command on PATH (`claude`, `codex`,
//! `cursor-agent` or `cursor`, `gemini`, `copilot`). `--agent` names the tools instead, and
//! `--no-skill` installs nothing. The skill goes where `hydo skill install --agent <tool>` puts
//! it, relative to DIR's repository: Claude Code gets the plugin folder `.claude/skills/hydo`
//! (the command `/hydo:onboard`), the other tools the skill folder `.agents/skills/onboard`.

use crate::ctx::Ctx;
use hydo_agents::{folder_for, Out, Skill, AGENTS, CLAUDE_COMMAND};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const HELP: &str =
    "usage: hydo onboard [DIR] [--compose FILE] [--agent claude|codex|cursor|copilot|gemini|all ...]
                    [--no-skill] [--no-resolve] [--auto [--seeds A-B] [--workers N] [--no-explore] [--retries] [--consistency]]
                    [--from-har FILE | --from-postman FILE [--service NAME]]
  starts onboarding the repository at DIR (default: this directory) and prints the next step:
  1. says what it found: a Compose file and its services (and the other Compose files of DIR),
     Dockerfiles, the main language by files, and an existing hydo/ folder;
  2. starts hydo/: with a Compose file, `hydo compose <file> --out hydo/hydo.yaml --images-dir
     images` (the services, ready to fill in); else, with a Helm chart, a Kustomize folder or
     Kubernetes manifests (chart/, charts/*, helm/, deploy/, k8s/, kubernetes/, manifests/, ...),
     `hydo k8s <it> --out hydo/hydo.yaml --images-dir images`; else `hydo init`. An existing
     hydo/ folder is never changed;
  3. installs the onboarding skill for the AI tools it finds (a .claude/, .codex/, .cursor/ or
     .gemini/ folder, or the claude, codex, cursor-agent, gemini or copilot command on PATH):
     Claude Code gets .claude/skills/hydo, whose command is /hydo:onboard, the other tools
     .agents/skills/onboard;
  4. prints the next step: open the AI tool and run the skill, or, without one, the three parts
     to fill in.
  --compose FILE: import this Compose file (relative to DIR), for example
     docker-compose-postgres.yml, instead of the first of docker-compose.yaml, docker-compose.yml,
     compose.yaml and compose.yml
  --agent NAME: install for these tools instead of the ones found (repeatable, or comma-separated)
  --no-skill: install no skill
  --no-resolve: pass --no-resolve to hydo compose (no registry lookups; the images stay tags)
  --auto: onboarding without a hand-written client (hydo/onboard/MANIFEST.md, \"A client without
     code\"). After the import it writes the plan of hydo's ready-made client hydo-drive
     (hydo/workload/helper_drive.conf), its commands and checks, and the messages check that
     reads every acknowledged write back. Then it fetches the images, builds the image, runs it
     once without faults, and explores 20 seeds of the process strategy without shrinks
     (hydo guide workflow, \"The first hour of exploring\"). A guest that used far less than its
     guest.ram_mib in the run without faults gets a smaller one first. A resource of the plan
     that the app refuses in that run is left out, and the run goes on without it; a plan without
     a resource runs without a workload, and its last line names what to add. Every service with
     a port must answer on it after the faults end; one that does not is named with its port. A
     run whose workload writes only to a database or a store beside the app says so in its last
     line, because none of its writes went through the app's own API. A step that needs a person
     stops with one line that names what to add. No skill is installed. Run it again to go on.
  --seeds A-B: the seeds of --auto's exploration (default 1-20); --workers N: its workers
  --no-explore: --auto stops after the clean run
  --retries: --auto's plan retries each write whose answer was lost with the same idempotency key
     or event id after the faults, and checks that the retry gets a correct answer within 60 s
     and that each key has one effect (docs/design/retry-tester.md)
  --consistency: --auto's plan also updates, reads, lists and deletes objects of the app's API from
     several clients at once, and the check api.<resource> judges what they saw: stale reads, reads
     that go back in time, deleted objects that come back, lost updates of a versioned API, and a
     list that disagrees after the faults (docs/design/api-consistency.md)
  --from-har FILE: the workload from a recorded session of the app, a HAR file that a browser's
     developer tools export (Network, \"Save all as HAR\"). Each kind of write that a later read of
     the session shows becomes a resource of hydo-drive's plan: the session's sign-in is made
     again, the ids that one answer gave and later requests sent become the plan's variables, and
     the text that the read showed becomes each item's own value. The pages that the session read
     without a sign-in must answer 2xx again after the faults end. On a new folder it goes with
     --auto (and implies it), in place of --auto's guesses for that service; on a folder that has
     hydo/hydo.yaml it writes the plan, its commands and its checks into it
     (docs/design/traffic-workloads.md)
  --from-postman FILE: the same from a Postman collection (format 2.0 or 2.1), whose test scripts
     name the variables that one answer gives the next request
  --service NAME: the service that the recording's requests went to, when its address names
     none (a session recorded through a published port such as localhost:8080)
  The exit status is 0 when onboarding went as far as asked (with --auto: its run without faults
  passed, whatever the exploration found), and 2 when a step stopped (1 before hydo 0.15.0).";

/// What `hydo onboard` was asked.
struct Args {
    dir: PathBuf,
    compose: Option<String>,
    agents: Option<Vec<String>>,
    skill: bool,
    no_resolve: bool,
    /// `--auto`: generate the client, build, run once clean, explore (crate::autogen).
    auto: bool,
    seeds: String,
    explore: bool,
    workers: Option<String>,
    /// `--from-har FILE` (true) or `--from-postman FILE` (false), Milestone 573.
    from: Option<(PathBuf, bool)>,
    service: Option<String>,
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let mut dir: Option<PathBuf> = None;
    let mut compose: Option<String> = None;
    let (mut agents, mut skill, mut no_resolve) = (None::<Vec<String>>, true, false);
    let (mut auto, mut seeds, mut explore) = (false, "1-20".to_string(), true);
    let mut workers: Option<String> = None;
    let mut from: Option<(PathBuf, bool)> = None;
    let mut service: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        let mut add = |v: &str| {
            agents
                .get_or_insert_with(Vec::new)
                .extend(v.split(',').filter(|x| !x.is_empty()).map(str::to_string))
        };
        if a == "--compose" {
            let v = argv
                .get(i + 1)
                .ok_or("--compose needs a Compose file (hydo onboard --help)")?;
            compose = Some(v.clone());
            i += 1;
        } else if let Some(v) = a.strip_prefix("--compose=") {
            compose = Some(v.to_string());
        } else if a == "--agent" {
            let v = argv.get(i + 1).ok_or(
                "--agent needs a tool name (claude, codex, cursor, copilot, gemini or all)",
            )?;
            add(v);
            i += 1;
        } else if let Some(v) = a.strip_prefix("--agent=") {
            add(v);
        } else if a == "--no-skill" {
            skill = false;
        } else if a == "--no-resolve" {
            no_resolve = true;
        } else if a == "--auto" {
            auto = true;
        } else if a == "--from-har" || a == "--from-postman" {
            let v = argv
                .get(i + 1)
                .ok_or(format!("{a} needs a file (hydo onboard --help)"))?;
            if from.is_some() {
                return Err("one recording only: --from-har or --from-postman".into());
            }
            from = Some((PathBuf::from(v), a == "--from-har"));
            i += 1;
        } else if let Some(v) = a.strip_prefix("--from-har=") {
            from = Some((PathBuf::from(v), true));
        } else if let Some(v) = a.strip_prefix("--from-postman=") {
            from = Some((PathBuf::from(v), false));
        } else if a == "--service" {
            service = Some(
                argv.get(i + 1)
                    .ok_or("--service needs a service's name (hydo onboard --help)")?
                    .clone(),
            );
            i += 1;
        } else if a == "--no-explore" {
            explore = false;
        } else if a == "--retries" {
            // Milestone 566 (tentative number): the retry tester's plan lines
            crate::autogen::RETRIES.store(true, std::sync::atomic::Ordering::Relaxed);
        } else if a == "--consistency" {
            // Milestone 571 (tentative number): the consistency workload of the API
            crate::autogen::CONSISTENCY.store(true, std::sync::atomic::Ordering::Relaxed);
        } else if a == "--seeds" {
            seeds = argv
                .get(i + 1)
                .ok_or("--seeds needs a range such as 1-20 (hydo onboard --help)")?
                .clone();
            i += 1;
        } else if let Some(v) = a.strip_prefix("--seeds=") {
            seeds = v.to_string();
        } else if a == "--workers" {
            workers = Some(
                argv.get(i + 1)
                    .ok_or("--workers needs a number (hydo onboard --help)")?
                    .clone(),
            );
            i += 1;
        } else if a.starts_with('-') {
            return Err(format!("unknown option {a} (hydo onboard --help)"));
        } else if dir.is_none() {
            dir = Some(PathBuf::from(a));
        } else {
            return Err(format!(
                "one directory only, got {a} too (hydo onboard --help)"
            ));
        }
        i += 1;
    }
    if let Some(v) = &mut agents {
        if v.iter().any(|x| x == "all") {
            *v = AGENTS.iter().map(|(k, _, _)| k.to_string()).collect();
        }
        if let Some(bad) = v.iter().find(|x| !AGENTS.iter().any(|(k, _, _)| k == x)) {
            return Err(format!(
                "unknown agent {bad} (known: {}, all)",
                AGENTS
                    .iter()
                    .map(|(k, _, _)| *k)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        v.dedup();
    }
    let dir = dir.unwrap_or_else(|| PathBuf::from("."));
    let dir = std::path::absolute(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.is_dir() {
        return Err(format!("no such directory: {}", dir.display()));
    }
    if service.is_some() && from.is_none() {
        return Err("--service goes with --from-har or --from-postman".into());
    }
    if let Some(c) = &compose {
        if !dir.join(c).is_file() {
            return Err(format!(
                "--compose {c}: no such file in {} (the other Compose files there: {})",
                dir.display(),
                list_or_none(&compose_files(&dir))
            ));
        }
    }
    Ok(Args {
        dir,
        compose,
        agents,
        skill,
        no_resolve,
        auto,
        seeds,
        explore,
        workers,
        from,
        service,
    })
}

const COMPOSE_FILES: [&str; 4] = [
    "docker-compose.yaml",
    "docker-compose.yml",
    "compose.yaml",
    "compose.yml",
];

/// The Compose files at the top of `dir`: the names `docker-compose*` and `compose*` that end in
/// `.yml` or `.yaml`, sorted. A repository often has several (one per database or setup), and
/// `hydo onboard` imports only one, so it names the others.
pub fn compose_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| {
                    (n.starts_with("docker-compose") || n.starts_with("compose"))
                        && (n.ends_with(".yml") || n.ends_with(".yaml"))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn list_or_none(v: &[String]) -> String {
    if v.is_empty() {
        "none".to_string()
    } else {
        v.join(", ")
    }
}

/// Where the Kubernetes deployment of a repository may live, in the order they are tried.
const K8S_PLACES: [&str; 12] = [
    "chart",
    "charts",
    "helm",
    "deploy",
    "deployment",
    "deployments",
    "k8s",
    "kubernetes",
    "manifests",
    "kustomize",
    "k8s-specifications",
    ".",
];

/// A Helm chart, a Kustomize folder or a folder of Kubernetes manifests in the repository at
/// `dir` (M243): the first of [`K8S_PLACES`] that is one, or one level below it (`charts/app`).
pub fn find_k8s(dir: &Path) -> Option<(PathBuf, &'static str)> {
    let what = |p: &Path| -> Option<&'static str> {
        match hydo_compose::k8s::kind_of_folder(p) {
            "helm" => Some("a Helm chart"),
            "kustomize" => Some("a Kustomize folder"),
            _ => hydo_compose::k8s::has_workloads(p).map(|_| "Kubernetes manifests"),
        }
    };
    for place in K8S_PLACES {
        let p = if place == "." {
            dir.to_path_buf()
        } else {
            dir.join(place)
        };
        if !p.is_dir() {
            continue;
        }
        // the repository's root counts only as a chart or a Kustomize folder
        if place == "." {
            return match hydo_compose::k8s::kind_of_folder(&p) {
                "helm" => Some((p, "a Helm chart")),
                "kustomize" => Some((p, "a Kustomize folder")),
                _ => None,
            };
        }
        if matches!(hydo_compose::k8s::kind_of_folder(&p), "helm" | "kustomize") {
            return what(&p).map(|w| (p, w));
        }
        let mut subs: Vec<PathBuf> = std::fs::read_dir(&p)
            .map(|r| {
                r.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|x| x.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        subs.sort();
        if let Some(s) = subs
            .iter()
            .find(|s| matches!(hydo_compose::k8s::kind_of_folder(s), "helm" | "kustomize"))
        {
            return what(s).map(|w| (s.clone(), w));
        }
        if let Some(w) = what(&p) {
            return Some((p, w));
        }
    }
    None
}

/// `p` relative to the repository at `dir`, for the printed lines.
fn rel_of(dir: &Path, p: &Path) -> String {
    match p.strip_prefix(dir) {
        Ok(r) if r.as_os_str().is_empty() => ".".into(),
        Ok(r) => r.display().to_string(),
        Err(_) => p.display().to_string(),
    }
}

/// The names under the top-level `services:` key of a Compose file (its first indentation level).
pub fn compose_services(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut indent: Option<usize> = None;
    for line in text.lines() {
        let t = line.trim_end();
        if t.is_empty() || t.trim_start().starts_with('#') {
            continue;
        }
        let lead = t.len() - t.trim_start().len();
        if lead == 0 {
            inside = t.starts_with("services:");
            indent = None;
            continue;
        }
        if !inside {
            continue;
        }
        let ind = *indent.get_or_insert(lead);
        if lead != ind {
            continue;
        }
        let s = t.trim_start();
        if let Some((k, rest)) = s.split_once(':') {
            let k = k.trim().trim_matches(|c| c == '"' || c == '\'');
            if !k.is_empty() && !k.starts_with('-') && (rest.is_empty() || rest.starts_with(' ')) {
                out.push(k.to_string());
            }
        }
    }
    out
}

/// The language of a file name's extension, for the files that name one.
fn language(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => "Rust",
        "go" => "Go",
        "py" => "Python",
        "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
        "ts" | "tsx" | "mts" => "TypeScript",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "scala" => "Scala",
        "rb" => "Ruby",
        "php" => "PHP",
        "cs" => "C#",
        "c" | "h" => "C",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "C++",
        "ex" | "exs" => "Elixir",
        "erl" | "hrl" => "Erlang",
        "swift" => "Swift",
        "zig" => "Zig",
        "clj" => "Clojure",
        "hs" => "Haskell",
        "ml" => "OCaml",
        "dart" => "Dart",
        _ => return None,
    })
}

/// Folders a look at the repository skips: hidden ones, dependencies and build outputs.
fn skipped_dir(n: &str) -> bool {
    n.starts_with('.')
        || matches!(
            n,
            "node_modules" | "target" | "vendor" | "dist" | "build" | "__pycache__" | "hydo-out"
        )
}

/// What the look at the repository found.
#[derive(Default)]
struct Found {
    files: usize,
    languages: BTreeMap<&'static str, usize>,
    dockerfiles: Vec<String>,
}

/// Walk `dir` (at most 6 levels and 50,000 files): the languages by file count and the
/// Dockerfiles.
fn look(top: &Path) -> Found {
    let mut f = Found::default();
    let mut stack = vec![(top.to_path_buf(), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut names: Vec<(String, bool)> = rd
            .filter_map(Result::ok)
            .map(|e| {
                let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                (e.file_name().to_string_lossy().into_owned(), is_dir)
            })
            .collect();
        names.sort();
        for (n, is_dir) in names {
            if is_dir {
                if depth < 6 && !skipped_dir(&n) && !(depth == 0 && n == "hydo") {
                    stack.push((d.join(&n), depth + 1));
                }
                continue;
            }
            f.files += 1;
            if f.files > 50_000 {
                return f;
            }
            if n == "Dockerfile" || n.starts_with("Dockerfile.") || n.ends_with(".Dockerfile") {
                let p = d.join(&n);
                let rel = p.strip_prefix(top).unwrap_or(&p).display().to_string();
                f.dockerfiles.push(rel);
            }
            if let Some(l) = language(&n) {
                *f.languages.entry(l).or_default() += 1;
            }
        }
    }
    f.dockerfiles.sort();
    f
}

/// The command that runs the generated `hydo/fetch-images.sh` (at `path`). The script looks for
/// `hydo-fetch-image` on PATH, and a hydo from `cargo install` or `hydo setup --get` keeps it in
/// its release directory, which is not on PATH: then the command names it with
/// `HYDO_FETCH_IMAGE`, so that the step works as printed.
fn fetch_command(ctx: &Ctx, path: &str) -> String {
    let script = format!("sh {path}");
    let Some(tool) = fetch_tool(ctx) else {
        return script;
    };
    let p = tool.display().to_string();
    let plain = p
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@=".contains(c));
    let p = if plain {
        p
    } else {
        format!("'{}'", p.replace('\'', "'\\''"))
    };
    format!("HYDO_FETCH_IMAGE={p} {script}")
}

/// The release's `hydo-fetch-image` when the generated `hydo/fetch-images.sh` would not find it:
/// it is not on PATH (a hydo from `cargo install` or `hydo setup --get`, or one called by its
/// path), and `HYDO_FETCH_IMAGE` does not name it already.
pub(crate) fn fetch_tool(ctx: &Ctx) -> Option<std::path::PathBuf> {
    let named = ctx.config.cli.fetch_image.is_some();
    fetch_tool_of(&ctx.root, named || on_path("hydo-fetch-image"))
}

/// [`fetch_tool`] once the environment is read: `found` when the script finds the tool by itself.
fn fetch_tool_of(root: &Path, found: bool) -> Option<std::path::PathBuf> {
    let tool = root.join("bin/hydo-fetch-image");
    (!found && tool.is_file()).then_some(tool)
}

/// Whether `cmd` is a program on PATH.
fn on_path(cmd: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| {
            let f = d.join(cmd);
            f.is_file()
                && std::fs::metadata(&f).is_ok_and(|m| {
                    use std::os::unix::fs::PermissionsExt;
                    m.permissions().mode() & 0o111 != 0
                })
        })
    })
}

/// The AI tools found for the repository at `top`, each with what showed it.
fn tools(top: &Path) -> Vec<(&'static str, String)> {
    let mut v = Vec::new();
    let probes: [(&str, &[&str], &[&str]); 5] = [
        ("claude", &[".claude"], &["claude"]),
        ("codex", &[".codex"], &["codex"]),
        ("cursor", &[".cursor"], &["cursor-agent", "cursor"]),
        (
            "copilot",
            &[".github/copilot-instructions.md"],
            &["copilot"],
        ),
        ("gemini", &[".gemini"], &["gemini"]),
    ];
    for (k, dirs, cmds) in probes {
        if let Some(d) = dirs.iter().find(|d| top.join(d).exists()) {
            v.push((k, format!("{d} in the repository")));
        } else if let Some(c) = cmds.iter().find(|c| on_path(c)) {
            v.push((k, format!("the {c} command")));
        }
    }
    v
}

fn name_of(agent: &str) -> &'static str {
    match agent {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "cursor" => "Cursor",
        "copilot" => "GitHub Copilot",
        "gemini" => "Gemini CLI",
        _ => "your AI tool",
    }
}

pub fn cmd_onboard(ctx: &Ctx, argv: &[String]) -> i32 {
    let mut a = match parse(argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("hydo: {e}");
            return 2;
        }
    };
    // Milestone 573 (tentative number): a recorded session of the app
    let recording = match &a.from {
        Some((p, har)) => match crate::traffic::load(p, *har, a.service.clone()) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("hydo: {e}");
                return 2;
            }
        },
        None => None,
    };
    let mut rc = 0;
    // a Compose import's images are copied in before anything else (the first of the next steps)
    let mut fetch_first = false;
    let dir = &a.dir;
    let shown = dir.display().to_string();
    println!("hydo: looking at {shown}");

    // 1. what is there
    let compose: Option<String> = a.compose.clone().or_else(|| {
        COMPOSE_FILES
            .into_iter()
            .find(|f| dir.join(f).is_file())
            .map(str::to_string)
    });
    let compose = compose.as_deref();
    let services = compose
        .map(|c| compose_services(&std::fs::read_to_string(dir.join(c)).unwrap_or_default()))
        .unwrap_or_default();
    let others: Vec<String> = compose_files(dir)
        .into_iter()
        .filter(|f| Some(f.as_str()) != compose)
        .collect();
    match compose {
        Some(c) if services.is_empty() => println!("  Compose file: {c} (no services found in it)"),
        Some(c) => println!(
            "  Compose file: {c}, {} service{}: {}",
            services.len(),
            if services.len() == 1 { "" } else { "s" },
            services.join(", ")
        ),
        None => println!("  Compose file: none"),
    }
    if !others.is_empty() {
        println!(
            "  other Compose files: {} ({})",
            others.join(", "),
            if compose.is_some() {
                "`hydo onboard --compose <file>` imports one of them instead"
            } else {
                "`hydo onboard --compose <file>` imports one of them"
            }
        );
    }
    // Kubernetes manifests, a Helm chart or a Kustomize folder (M243): said when there is one
    let k8s = find_k8s(dir);
    if let Some((p, what)) = &k8s {
        println!("  Kubernetes: {} ({what})", rel_of(dir, p));
    }
    let found = look(dir);
    match found.dockerfiles.len() {
        0 => println!("  Dockerfile: none"),
        n if n <= 5 => println!("  Dockerfile: {}", found.dockerfiles.join(", ")),
        n => println!(
            "  Dockerfile: {} and {} more",
            found.dockerfiles[..5].join(", "),
            n - 5
        ),
    }
    let mut langs: Vec<(&str, usize)> = found.languages.iter().map(|(k, v)| (*k, *v)).collect();
    langs.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
    match langs.first() {
        None => println!("  main language: none found ({} files)", found.files),
        Some((l, n)) => {
            let others: Vec<String> = langs[1..]
                .iter()
                .take(2)
                .map(|(l, n)| format!("{l} {n}"))
                .collect();
            println!(
                "  main language: {l} ({n} file{}{})",
                if *n == 1 { "" } else { "s" },
                if others.is_empty() {
                    String::new()
                } else {
                    format!("; then {}", others.join(", "))
                }
            );
        }
    }
    let had_hydo = dir.join("hydo").exists();
    if had_hydo {
        let m = if dir.join("hydo/hydo.yaml").is_file() {
            "hydo/ with hydo/hydo.yaml"
        } else {
            "hydo/ (without hydo/hydo.yaml)"
        };
        println!("  hydo folder: {m}");
    } else {
        println!("  hydo folder: none yet");
    }
    if let Some(rec) = recording {
        let n = crate::traffic::app_steps(
            &rec.steps,
            &crate::traffic::main_origin(&rec.steps).unwrap_or_default(),
        )
        .len();
        println!(
            "  recording: {} ({} requests of {} to the app)",
            rec.label,
            n,
            rec.steps.len()
        );
        if had_hydo && !a.auto {
            return match crate::traffic::add_to_folder(dir, &rec) {
                Ok(lines) => {
                    for l in lines {
                        println!("hydo: {l}");
                    }
                    println!();
                    println!("Next: check the folder and run it once without faults:");
                    println!("  hydo build hydo/hydo.yaml --check && hydo build hydo/hydo.yaml && hydo run \"disk=none | run\"");
                    println!("  (the trial write of `hydo-drive init` names a line of hydo/workload/helper_drive.conf that the app refuses)");
                    0
                }
                Err(e) => {
                    println!("hydo: {e}");
                    2
                }
            };
        }
        if !had_hydo && !a.auto {
            println!("hydo: a new folder from a recording goes with --auto: generating the client from the recording");
            a.auto = true;
        }
        crate::traffic::set_current(Some(rec));
    }

    // 2. start the folder
    let clock = ctx.config.cli.init_clock_start;
    if a.auto {
        if let Some(line) =
            crate::autogen::refuse_start(dir, had_hydo, compose.is_some() || k8s.is_some())
        {
            println!("hydo: {line}");
            return 1;
        }
    }
    if had_hydo {
        println!(
            "hydo: hydo/ exists, so it is left as it is (hydo onboard never changes it); \
             `hydo build hydo/hydo.yaml --check` checks it"
        );
    } else if let Some(c) = compose {
        // from the folder itself, relative paths: the import's header then names its commands
        // from the repository's root (`hydo build hydo/hydo.yaml`, `sh hydo/fetch-images.sh`),
        // as every page does (0.3.3, a reader of docs/ONBOARD.md)
        let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let in_dir = std::env::current_dir()
            .map(|d| canon(&d) == canon(dir))
            .unwrap_or(false);
        let (cfile, out) = if in_dir {
            (c.to_string(), "hydo/hydo.yaml".to_string())
        } else {
            (
                dir.join(c).display().to_string(),
                dir.join("hydo/hydo.yaml").display().to_string(),
            )
        };
        let out_path = out.clone();
        let mut args = vec![
            cfile,
            "--out".into(),
            out,
            "--images-dir".into(),
            "images".into(),
        ];
        if a.no_resolve {
            args.push("--no-resolve".into());
        }
        println!("hydo: starting hydo/ from {c}: hydo compose {c} --out hydo/hydo.yaml --images-dir images");
        hydo_compose::NO_NEXT_LINE.store(true, std::sync::atomic::Ordering::Relaxed);
        let r = hydo_compose::main_clock(&args, clock);
        if r != 0 {
            rc = 1;
            println!(
                "hydo: hydo compose stopped (above). Fix what it says and run it again in {shown}:\n\
                 hydo:   hydo compose {c} --out hydo/hydo.yaml --images-dir images\n\
                 hydo: (--no-resolve skips the registry when there is no network)"
            );
        } else {
            // Milestone 489 (tentative number): images that are here already are read for
            // programs that gather entropy from the clock
            crate::delegated::compose_clock_jitter(ctx, &out_path);
            let mut so = std::io::stdout().lock();
            let mut out = Out::new(&mut so);
            // Milestone 543 (tentative number): the values that the import made up for
            // variables that nothing sets, which a person checks before trusting a run
            let made = hydo_compose::MADE_UP
                .lock()
                .map(|m| m.clone())
                .unwrap_or_default();
            if !made.is_empty() {
                let _ = out.put(&format!(
                    "hydo: the import made up {} value{} for variables of the Compose file that nothing sets (one value per name, in every service that uses it; a value in .env replaces it):\n",
                    made.len(),
                    if made.len() == 1 { "" } else { "s" }
                ));
                for (k, v, why) in &made {
                    let _ = out.put(&format!("hydo:   {k}={v}: {why}\n"));
                }
            }
            if let Ok(lines) = hydo_agents::update_gitignore(
                &dir.join(".gitignore"),
                &[".hydo/", "hydo/images/", "hydo-out/"],
            ) {
                for l in lines {
                    let _ = out.put(&format!("hydo: added {l} to .gitignore\n"));
                }
            }
            if let Ok(b) = hydo_agents::agents_block() {
                if let Ok(r) = hydo_agents::update_agents_md(&dir.join("AGENTS.md"), &b) {
                    let _ = out.put(&format!("hydo: AGENTS.md: hydo section {r}\n"));
                }
            }
            fetch_first = true;
        }
    } else if let Some((p, what)) = &k8s {
        let shown_p = rel_of(dir, p);
        let out = dir.join("hydo/hydo.yaml").display().to_string();
        let mut args = vec![
            p.display().to_string(),
            "--out".into(),
            out,
            "--images-dir".into(),
            "images".into(),
        ];
        if a.no_resolve {
            args.push("--no-resolve".into());
        }
        println!("hydo: starting hydo/ from {shown_p} ({what}): hydo k8s {shown_p} --out hydo/hydo.yaml --images-dir images");
        let r = hydo_compose::k8s::main(&args, clock);
        if r != 0 {
            rc = 1;
            println!(
                "hydo: hydo k8s stopped (above). Fix what it says and run it again in {shown}:\n\
                 hydo:   hydo k8s {shown_p} --out hydo/hydo.yaml --images-dir images\n\
                 hydo: (a chart takes --values FILE and --set KEY=VALUE; --no-resolve skips the registry)"
            );
        } else {
            let mut so = std::io::stdout().lock();
            let mut out = Out::new(&mut so);
            if let Ok(lines) = hydo_agents::update_gitignore(
                &dir.join(".gitignore"),
                &[".hydo/", "hydo/images/", "hydo-out/"],
            ) {
                for l in lines {
                    let _ = out.put(&format!("hydo: added {l} to .gitignore\n"));
                }
            }
            if let Ok(b) = hydo_agents::agents_block() {
                if let Ok(r) = hydo_agents::update_agents_md(&dir.join("AGENTS.md"), &b) {
                    let _ = out.put(&format!("hydo: AGENTS.md: hydo section {r}\n"));
                }
            }
            fetch_first = true;
        }
    } else {
        println!("hydo: starting hydo/ with hydo init");
        let args = vec!["--dir".to_string(), shown.clone()];
        let r = hydo_agents::run_with("init-quiet", &args, &ctx.root, clock);
        if r != 0 {
            return r;
        }
    }

    if a.auto {
        if rc != 0 {
            return rc;
        }
        // Milestone 509 (tentative number): `--auto` runs the generated fetch script itself, so it
        // names the release's `hydo-fetch-image` as the printed command does (a coding agent that
        // called hydo by its path, as the skill says, got "fetching the images stopped").
        let tool = fetch_tool(ctx);
        return crate::autogen::run_auto(
            dir,
            had_hydo,
            &a.seeds,
            a.workers.as_deref(),
            a.explore,
            tool.as_deref(),
        );
    }

    // 3. the skill
    let top = hydo_agents::repo_root(dir);
    let chosen: Vec<(String, String)> = match &a.agents {
        Some(v) => v
            .iter()
            .map(|k| (k.clone(), "--agent".to_string()))
            .collect(),
        None => tools(&top)
            .into_iter()
            .map(|(k, why)| (k.to_string(), why))
            .collect(),
    };
    let mut installed: Vec<String> = Vec::new();
    if !a.skill {
        println!("hydo: no skill installed (--no-skill)");
    } else if chosen.is_empty() {
        println!("hydo: no AI coding tool found (no .claude/, .codex/, .cursor/ or .gemini/ folder, and no claude, codex, cursor-agent, gemini or copilot command)");
    } else {
        let sk = Skill::find(&ctx.root);
        let mut done: Vec<PathBuf> = Vec::new();
        for (k, why) in &chosen {
            let Some((_, d, _)) = AGENTS.iter().find(|(x, _, _)| x == k) else {
                continue;
            };
            let t = top.join(d).join(folder_for(d));
            println!("hydo: {} ({why})", name_of(k));
            if !done.contains(&t) {
                let mut so = std::io::stdout().lock();
                let mut out = Out::new(&mut so);
                if let Err(e) = hydo_agents::copy_skill(&sk, &t, false, &mut out) {
                    println!("hydo: the skill was not installed: {e}");
                    continue;
                }
                done.push(t);
            }
            installed.push(k.clone());
        }
        // only a git repository has something to commit to (Milestone 239: the advice came in
        // a plain folder too); `top` is the repository's top when there is one
        if !done.is_empty() && top.join(".git").exists() {
            println!("hydo: commit the copied folder so that everyone working in the repository gets the skill");
        }
    }

    // 4. the next step
    println!();
    let here = if *dir == std::env::current_dir().unwrap_or_default() {
        "here".to_string()
    } else {
        format!("in {shown}")
    };
    // one ordered list of next steps: hydo compose's own `next:` line above says the same in
    // other words (0.3.3, a reader found three next steps from three places)
    if fetch_first {
        let script = if here == "here" {
            "hydo/fetch-images.sh".to_string()
        } else {
            format!("{}/hydo/fetch-images.sh", shown.trim_end_matches('/'))
        };
        println!(
            "First: copy the images in once (needs network): {}",
            fetch_command(ctx, &script)
        );
    }
    if let Some(k) = installed.first() {
        if k == "claude" {
            println!("Next: open Claude Code {here} and run {CLAUDE_COMMAND}");
            println!("      (accept the folder's trust prompt: the plugin loads after it). It asks about your");
            println!("      system and fills in hydo/ with you.");
        } else {
            println!(
                "Next: open {} {here} and ask it to use the onboard skill to set up hydo for this project.",
                name_of(k)
            );
            println!("      It asks about your system and fills in hydo/ with you.");
        }
        for k in &installed[1..] {
            if k == "claude" {
                println!("      In Claude Code the command is {CLAUDE_COMMAND}.");
            } else {
                println!("      In {}, ask it to use the onboard skill.", name_of(k));
            }
        }
    } else if fetch_first {
        // the import wrote the services: what is left is the test (0.3.4's docs review)
        println!("Next: replace the import's two placeholders in hydo/hydo.yaml (`hydo guide workflow`):");
        println!(
            "  1. workload.run: write a client that uses your system as commands in hydo/workload/"
        );
        println!("     (create the folder; hydo guide composer), and delete workload.run");
        println!("     (keep workload.steps and workload.timeout)");
        println!("  2. the TODO invariant: write the rules that must hold as checks in hydo/checks/, or a");
        println!("     `type: messages` check for a queue or a log (hydo guide checks, hydo guide messages)");
        println!("Check the folder after each change: hydo build hydo/hydo.yaml --check");
    } else {
        println!("Next: fill in three things in hydo/ (`hydo guide workflow` walks through them):");
        println!("  1. how to start your system: one service per process in hydo/hydo.yaml (hydo guide services)");
        println!("  2. a client that uses it: commands in hydo/workload/ that record what the system confirmed");
        println!("     (hydo guide composer)");
        println!(
            "  3. the rules that must hold: checks in hydo/checks/, or a `type: messages` check in"
        );
        println!(
            "     hydo/hydo.yaml for a queue or a log (hydo guide checks, hydo guide messages)"
        );
        println!("Check the folder after each change: hydo build hydo/hydo.yaml --check");
    }
    rc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_of_a_compose_file() {
        let t = "version: '3'\nservices:\n  web:\n    image: nginx\n    ports: [\"80:80\"]\n  \"db\":\n    image: postgres\n  # a comment\n  worker:\n    build: .\nvolumes:\n  data:\n";
        assert_eq!(compose_services(t), ["web", "db", "worker"]);
        assert!(compose_services("x: 1\n").is_empty());
    }

    #[test]
    fn auto_names_the_releases_fetch_tool_when_the_script_would_not_find_it() {
        // Milestone 509 (tentative number): a hydo called by its path (the skill says to, when
        // hydo is not on PATH) ran `--auto`'s fetch script without the release's tool
        let d = std::env::temp_dir().join(format!("hydo-onboard-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        assert_eq!(fetch_tool_of(&d, false), None, "no tool in the release");
        std::fs::write(d.join("bin/hydo-fetch-image"), "").unwrap();
        assert_eq!(
            fetch_tool_of(&d, false),
            Some(d.join("bin/hydo-fetch-image"))
        );
        assert_eq!(fetch_tool_of(&d, true), None, "on PATH or named already");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn kubernetes_deployments_are_found() {
        let d = std::env::temp_dir().join(format!("hydo-onboard-k8s-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("docs")).unwrap();
        assert!(find_k8s(&d).is_none());
        // a folder of manifests
        std::fs::create_dir_all(d.join("k8s")).unwrap();
        std::fs::write(
            d.join("k8s/web.yaml"),
            "apiVersion: apps/v1\nkind: Deployment\nmetadata: {name: web}\n",
        )
        .unwrap();
        assert_eq!(
            find_k8s(&d).map(|(p, w)| (rel_of(&d, &p), w)),
            Some(("k8s".into(), "Kubernetes manifests"))
        );
        // a chart one level below charts/ comes first
        std::fs::create_dir_all(d.join("charts/app")).unwrap();
        std::fs::write(d.join("charts/app/Chart.yaml"), "name: app\n").unwrap();
        assert_eq!(
            find_k8s(&d).map(|(p, w)| (rel_of(&d, &p), w)),
            Some(("charts/app".into(), "a Helm chart"))
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn languages_by_extension() {
        assert_eq!(language("main.go"), Some("Go"));
        assert_eq!(language("a.tsx"), Some("TypeScript"));
        assert_eq!(language("README.md"), None);
        assert_eq!(language("Makefile"), None);
    }
}
