//! Milestone 496 (tentative number): a service that starts as root and gives its work to another
//! user in its entrypoint script (`gosu postgres`, `su-exec redis`, `setpriv --reuid=redis`,
//! `chpst -u`, `runuser -u`, `s6-setuidgid`). Its folders on the data disk start empty and owned
//! by root, as Docker makes a bind folder that does not exist. Many such images give their own
//! folders to the user before the switch, but not a folder that the Compose file puts elsewhere.
//! `hydo build --check` names the user and its numbers from the image's `/etc/passwd`, and
//! `hydo onboard --auto` gives the service's empty data folders to it (`owner:`), as a person's
//! `chown` of a bind folder does before the first start.

use crate::oci::OciService;
use regex::Regex;

/// The words of the warning that `hydo onboard --auto` looks for.
pub const MARK: &str = "switches to the user";

/// The largest entrypoint script that is read.
const MAX_SCRIPT: u64 = 256 * 1024;

/// The user that a shell script switches to, the tool, and the line (1-based): the first
/// switch whose user is a name or numbers, after the script's own defaults and `env` fill in a
/// variable (`gosu "$USER"`, `: "${USER:=redis}"`). None for a switch to root or to a user that
/// stays a variable.
pub fn switch_of(script: &str, env: &[(String, String)]) -> Option<(String, String, usize)> {
    let tools = Regex::new(
        r#"(?x)
        \b(?P<tool>gosu|su-exec)\s+(?:--\S+\s+)*(?P<a>\S+)
        |\b(?P<tool2>chpst)\b[^\n;|&]*?\s-u\s*(?P<b>\S+)
        |\b(?P<tool3>setpriv)\b[^\n;|&]*?--reuid[=\s]\s*(?P<c>\S+)
        |\b(?P<tool4>runuser)\s+(?:-\w+\s+)*?-u\s+(?P<d>\S+)
        |\b(?P<tool5>s6-setuidgid)\s+(?P<e>\S+)
        "#,
    )
    .ok()?;
    let gid_re = Regex::new(r"--regid[=\s]\s*(\S+)").ok()?;
    for (i, raw) in script.lines().enumerate() {
        let line = raw.trim_start();
        if line.starts_with('#') {
            continue;
        }
        // a line that runs the tool, not one that names it in a message or a test of it
        let Some(c) = tools.captures(line) else {
            continue;
        };
        let (tool, who) = [
            ("tool", "a"),
            ("tool2", "b"),
            ("tool3", "c"),
            ("tool4", "d"),
            ("tool5", "e"),
        ]
        .iter()
        .find_map(|(t, w)| Some((c.name(t)?.as_str(), c.name(w)?.as_str())))?;
        let before = &line[..c.get(0).map(|m| m.start()).unwrap_or(0)];
        if before.contains("echo") || before.contains("command -v") || before.contains("which ") {
            continue;
        }
        let Some(mut user) = fill(&unquote(who), script, env) else {
            continue;
        };
        if tool == "setpriv" {
            if let Some(g) = gid_re.captures(line).and_then(|g| g.get(1)) {
                if let Some(g) = fill(&unquote(g.as_str()), script, env) {
                    user = format!("{user}:{g}");
                }
            }
        }
        let name = user.split(':').next().unwrap_or("");
        if name.is_empty()
            || matches!(name, "root" | "0")
            || user.contains('$')
            || !user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
        {
            continue;
        }
        return Some((user, tool.to_string(), i + 1));
    }
    None
}

/// A shell word without its quotes (`"$USER":"${GROUP:-app}"` → `$USER:${GROUP:-app}`).
fn unquote(w: &str) -> String {
    w.chars().filter(|c| *c != '"' && *c != '\'').collect()
}

/// A word with its variables filled in from the service's environment or the script's own
/// default (`VAR=value`, `${VAR:-value}`, `${VAR:=value}`); None when one stays unknown.
fn fill(w: &str, script: &str, env: &[(String, String)]) -> Option<String> {
    let var = Regex::new(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)(?::?[-=]([^}]*))?\}?").ok()?;
    let mut out = String::new();
    let mut last = 0;
    for c in var.captures_iter(w) {
        let m = c.get(0)?;
        out.push_str(&w[last..m.start()]);
        let name = c.get(1)?.as_str();
        let v = env
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .or_else(|| c.get(2).map(|d| d.as_str().to_string()))
            .or_else(|| script_default(script, name))?;
        out.push_str(&v);
        last = m.end();
    }
    out.push_str(&w[last..]);
    Some(out)
}

/// A script's own value of a variable: `VAR=value` (or `export VAR=value`) at a line's start,
/// else a default `${VAR:-value}` or `${VAR:=value}` anywhere.
fn script_default(script: &str, name: &str) -> Option<String> {
    let set = Regex::new(&format!(
        r#"(?m)^\s*(?:export\s+|local\s+|readonly\s+)?{}=(?:"([^"$]+)"|'([^']+)'|([^\s"'$;]+))"#,
        regex::escape(name)
    ))
    .ok()?;
    if let Some(c) = set.captures(script) {
        return c
            .get(1)
            .or_else(|| c.get(2))
            .or_else(|| c.get(3))
            .map(|m| m.as_str().to_string());
    }
    let dflt = Regex::new(&format!(r"\$\{{{}:?[-=]([^}}$]+)\}}", regex::escape(name))).ok()?;
    dflt.captures(script).and_then(|c| c.get(1)).map(|m| {
        m.as_str()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_string()
    })
}

/// The numbers `<uid>:<gid>` of `user` (`name`, `uid`, `name:group`, `uid:gid`) from the image's
/// `/etc/passwd` and `/etc/group`: the named group, else the user's group, else for a user id
/// that the image does not name the id itself. None for a name that `/etc/passwd` lacks.
pub fn numbers(user: &str, passwd: &str, group: &str) -> Option<String> {
    let num = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let (u, g) = match user.split_once(':') {
        Some((u, g)) => (u, Some(g)),
        None => (user, None),
    };
    let entry: Option<Vec<&str>> = passwd
        .lines()
        .map(|l| l.split(':').collect::<Vec<_>>())
        .find(|x| x.len() >= 4 && (x[0] == u || (num(u) && x[2] == u)));
    let uid = match (&entry, num(u)) {
        (_, true) => u.to_string(),
        (Some(x), false) => x[2].to_string(),
        (None, false) => return None,
    };
    let gid = match g.filter(|g| !g.is_empty()) {
        Some(g) if num(g) => g.to_string(),
        Some(g) => group
            .lines()
            .map(|l| l.split(':').collect::<Vec<_>>())
            .find(|x| x.len() >= 3 && x[0] == g)
            .map(|x| x[2].to_string())?,
        None => match &entry {
            Some(x) => x[3].to_string(),
            None => uid.clone(),
        },
    };
    (num(&uid) && num(&gid)).then(|| format!("{uid}:{gid}"))
}

/// The files of an image's tree that [`follow`] reads: a regular file of at most
/// [`MAX_SCRIPT`] bytes, and the paths that a pattern with `*` parts matches.
pub trait Tree {
    fn file(&self, p: &str) -> Option<crate::oci::ImageFile>;
    fn matching(&self, pat: &str) -> Vec<String>;
}

impl Tree for crate::oci::TreeView<'_> {
    fn file(&self, p: &str) -> Option<crate::oci::ImageFile> {
        self.read(p, MAX_SCRIPT).ok().flatten()
    }
    fn matching(&self, pat: &str) -> Vec<String> {
        self.glob(pat)
    }
}

/// A switch that [`follow`] found: the user, the tool, the line, and the scripts from the
/// entrypoint to the one that switches.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub user: String,
    pub tool: String,
    pub line: usize,
    pub chain: Vec<String>,
}

/// Programs that start the next word of their command line as the program: an init for
/// process 1 (`tini -- /docker-entrypoint.sh`).
const WRAPPERS: &[&str] = &[
    "tini",
    "tini-static",
    "dumb-init",
    "catatonit",
    "docker-init",
];

/// Their flags that take a value (`tini -p SIGTERM`, `dumb-init -r 15:2`).
const WRAPPER_VALUES: &[&str] = &["-p", "-e", "-r", "-l"];

/// Shells that run the script that their first word names (`sh /app/start.sh`).
const SHELLS: &[&str] = &["sh", "bash", "ash", "dash"];

/// Supervisors that run each service's `run` script of a folder (`s6-svscan /etc/s6`,
/// `runsvdir -P /etc/service`).
const SUPERVISORS: &[&str] = &["s6-svscan", "runsvdir"];

/// How many levels of scripts below the entrypoint [`follow`] reads.
const LEVELS: usize = 2;

/// A shell line's words, with their quotes taken off (`'a b'`, `"$X"`, `\ `).
pub fn shell_words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut any = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                any = true;
                for x in chars.by_ref() {
                    if x == '\'' {
                        break;
                    }
                    cur.push(x);
                }
            }
            '"' => {
                any = true;
                while let Some(x) = chars.next() {
                    match x {
                        '"' => break,
                        '\\' => {
                            if let Some(y) = chars.next() {
                                cur.push(y);
                            }
                        }
                        _ => cur.push(x),
                    }
                }
            }
            '\\' => {
                if let Some(y) = chars.next() {
                    cur.push(y);
                    any = true;
                }
            }
            c if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// What a command line starts: the files to try for its program, and its arguments.
type Start = (Vec<String>, Vec<String>);

/// What a command line starts: the files to try for its program (a script, after the wrappers
/// and shells before it), or a supervisor's folder as `<dir>/*/run`, and the program's
/// arguments. None for `sh -c` and an empty line.
fn program(words: &[String], dir: &str, workdir: &str, env: &[(String, String)]) -> Option<Start> {
    let mut i = 0;
    loop {
        let w = words.get(i)?;
        let base = w.rsplit('/').next().unwrap_or("");
        if WRAPPERS.contains(&base) {
            i += 1;
            while let Some(x) = words.get(i) {
                if x == "--" {
                    i += 1;
                    break;
                }
                if !x.starts_with('-') {
                    break;
                }
                i += if WRAPPER_VALUES.contains(&x.as_str()) {
                    2
                } else {
                    1
                };
            }
            continue;
        }
        if SHELLS.contains(&base) {
            i += 1;
            while let Some(x) = words.get(i).filter(|x| x.starts_with('-')) {
                if x.contains('c') {
                    return None;
                }
                i += 1;
            }
            continue;
        }
        if SUPERVISORS.contains(&base) {
            let d = words[i + 1..].iter().rfind(|x| !x.starts_with('-'))?;
            return Some((
                vec![format!("{}/*/run", d.trim_end_matches('/'))],
                Vec::new(),
            ));
        }
        let cands = if w.starts_with('/') {
            vec![w.clone()]
        } else if let Some(r) = w.strip_prefix("./") {
            vec![format!("{}/{r}", dir.trim_end_matches('/'))]
        } else if w.contains('/') {
            vec![format!("{}/{w}", workdir.trim_end_matches('/'))]
        } else {
            let path = env
                .iter()
                .rev()
                .find(|(k, _)| k == "PATH")
                .map(|(_, v)| v.as_str())
                .unwrap_or("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
            path.split(':')
                .filter(|d| d.starts_with('/'))
                .map(|d| format!("{}/{w}", d.trim_end_matches('/')))
                .collect()
        };
        return Some((cands, words[i + 1..].to_vec()));
    }
}

/// The command lines that a script starts: `exec "$@"` (the script's own arguments), `exec`,
/// `source` or `.` of a file, a line that runs a script by its path, a shell, a wrapper or a
/// supervisor. Variables are filled from the environment and the script's own defaults; a
/// line whose program stays a variable is left out.
fn calls(script: &str, args: &[String], me: &str, env: &[(String, String)]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for raw in script.lines() {
        let line = raw.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        for cmd in line.split([';', '&', '|']) {
            let mut ws = shell_words(cmd);
            // the words before the program
            while let Some(f) = ws.first() {
                let f = f.as_str();
                let assign = f.contains('=') && !f.starts_with('=') && !f.starts_with('-');
                if assign
                    || matches!(
                        f,
                        "exec" | "then" | "else" | "do" | "{" | "(" | "command" | "nohup" | "!"
                    )
                {
                    ws.remove(0);
                } else {
                    break;
                }
            }
            let Some(first) = ws.first().cloned() else {
                continue;
            };
            if matches!(first.as_str(), "$@" | "${@}" | "$*") {
                out.push(args.to_vec());
                continue;
            }
            let sourced = matches!(first.as_str(), "source" | ".");
            if sourced {
                ws.remove(0);
            }
            let Some(prog) = ws.first() else {
                continue;
            };
            let base = prog.rsplit('/').next().unwrap_or("");
            let known = WRAPPERS.contains(&base)
                || SUPERVISORS.contains(&base)
                || (SHELLS.contains(&base) && ws.len() > 1);
            let pathy = prog.starts_with('/') || prog.starts_with("./") || prog.starts_with('$');
            if !(sourced || known || pathy) {
                continue;
            }
            let mut filled = Vec::new();
            for w in &ws {
                if matches!(w.as_str(), "$@" | "${@}") {
                    filled.extend(args.iter().cloned());
                    continue;
                }
                let w = w.replace("${BASH_SOURCE}", me).replace("$BASH_SOURCE", me);
                let w = if w == "$0" { me.to_string() } else { w };
                match fill(&w, script, env) {
                    Some(x) => filled.push(x),
                    None => break,
                }
            }
            if filled.is_empty() || filled[0].contains('$') || filled[0] == me {
                continue;
            }
            if sourced && !filled[0].contains('/') {
                filled[0] = format!("./{}", filled[0]);
            }
            out.push(filled);
        }
    }
    out
}

/// Milestone 501 (tentative number): the switch of a service's start: its entrypoint script,
/// after the wrappers before it (`tini --`), and, when that script does not switch, the scripts
/// that it starts, to [`LEVELS`] levels: `exec "$@"` with the image's command, `exec`,
/// `source` and `.` of a file, a script run by its path, and a supervisor's `run` scripts
/// (`s6-svscan /etc/s6` runs `/etc/s6/*/run`). The first script that switches wins.
pub fn follow(
    tree: &dyn Tree,
    final_cmd: &str,
    workdir: &str,
    env: &[(String, String)],
) -> Option<Found> {
    follow_with(tree, final_cmd, workdir, env, &|script| {
        switch_of(script, env)
    })
    .map(|((user, tool, line), chain)| Found {
        user,
        tool,
        line,
        chain,
    })
}

/// Milestone 558 (tentative number): [`follow`] with another question for each script: the
/// first script of the start for which `find` answers, with its answer and the chain of scripts
/// to it (the entrypoint first).
pub fn follow_with<T>(
    tree: &dyn Tree,
    final_cmd: &str,
    workdir: &str,
    env: &[(String, String)],
    find: &dyn Fn(&str) -> Option<T>,
) -> Option<(T, Vec<String>)> {
    let words = shell_words(final_cmd);
    let first = program(&words, workdir, workdir, env)?;
    let mut queue: Vec<(Start, Vec<String>)> = vec![(first, Vec::new())];
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for _ in 0..=LEVELS {
        let mut next = Vec::new();
        for ((cands, args), chain) in queue {
            let paths: Vec<String> = cands
                .iter()
                .flat_map(|c| {
                    if c.contains('*') {
                        tree.matching(c)
                    } else {
                        vec![c.clone()]
                    }
                })
                .collect();
            let many = cands.iter().any(|c| c.contains('*'));
            for p in paths {
                let Some((path, bytes)) = tree.file(&p) else {
                    continue;
                };
                if !bytes.starts_with(b"#!") || bytes.iter().take(4096).any(|b| *b == 0) {
                    // a program, not a script: its start ends here
                    if many {
                        continue;
                    }
                    break;
                }
                if !seen.insert(path.clone()) {
                    if many {
                        continue;
                    }
                    break;
                }
                let script = String::from_utf8_lossy(&bytes).to_string();
                let mut chain = chain.clone();
                chain.push(path.clone());
                if let Some(t) = find(&script) {
                    return Some((t, chain));
                }
                let dir = path.rsplit_once('/').map(|x| x.0).unwrap_or("/");
                for ws in calls(&script, &args, &path, env) {
                    if let Some(c) = program(&ws, dir, workdir, env) {
                        next.push((c, chain.clone()));
                    }
                }
                if !many {
                    break;
                }
            }
        }
        queue = next;
        if queue.is_empty() {
            break;
        }
    }
    None
}

/// Milestone 523 (tentative number): whether a script of the start gives the folder `dst` to
/// the user before it switches: a `chown` of the folder or, with `-R`, of a folder above it, or a
/// `find` over such a folder that runs `chown` (`find "$PGDATA" \! -user postgres -exec chown
/// postgres '{}' +`, with `PGDATA` from the environment). A folder that stays a variable the
/// script computes (MariaDB's and MySQL's `find "$DATADIR" ...`, whose `DATADIR` comes from the
/// server's own configuration) counts as the data folder: the official database images give
/// their data folder to their user this way, and their runs took writes without `owner:`
/// (Milestone 509: PostgreSQL, MariaDB and MongoDB). A relative folder is the working
/// directory's (`chown -R dfly .`, which does not give Dragonfly's `--dir /var/lib/dfly`).
pub fn given(scripts: &[String], dst: &str, workdir: &str, env: &[(String, String)]) -> bool {
    let dst = dst.trim_end_matches('/');
    for script in scripts {
        for raw in script.lines() {
            let line = raw.trim();
            if line.starts_with('#') {
                continue;
            }
            for cmd in line.split([';', '&', '|']) {
                let ws = shell_words(cmd);
                let (targets, recursive): (Vec<&String>, bool) =
                    if let Some(f) = ws.iter().position(|w| w == "find") {
                        if !ws[f..].iter().any(|w| w == "chown") {
                            continue;
                        }
                        (
                            ws[f + 1..]
                                .iter()
                                .take_while(|w| {
                                    !w.starts_with('-')
                                        && !w.starts_with('!')
                                        && !w.starts_with('(')
                                        && *w != "\\!"
                                })
                                .collect(),
                            true,
                        )
                    } else if let Some(c) = ws.iter().position(|w| w == "chown") {
                        let args: Vec<&String> = ws[c + 1..].iter().collect();
                        let recursive = args.iter().any(|a| {
                            a.starts_with('-') && !a.starts_with("--") && a.contains('R')
                                || *a == "--recursive"
                        });
                        let rest: Vec<&String> =
                            args.into_iter().filter(|a| !a.starts_with('-')).collect();
                        (rest.into_iter().skip(1).collect(), recursive)
                    } else {
                        continue;
                    };
                for t in targets {
                    let Some(t) = fill(&unquote(t), script, env).filter(|t| !t.contains('$'))
                    else {
                        return true;
                    };
                    let t = if t.starts_with('/') {
                        t
                    } else {
                        format!("{}/{t}", workdir.trim_end_matches('/'))
                    };
                    let t = t.trim_end_matches("/.").trim_end_matches('/');
                    if t == dst || (recursive && dst.starts_with(&format!("{t}/"))) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// The warning for each service that starts as root, keeps folders on the data disk without
/// `owner:`, and whose entrypoint script switches to another user: its numbers, and the line of
/// the script. The image's files are read from its layers; an image that cannot be read gives
/// no warning.
pub fn warnings(oci: &[OciService]) -> Vec<String> {
    let mut out = Vec::new();
    for o in oci
        .iter()
        .filter(|o| o.user.is_empty() && o.version.is_none())
    {
        let dsts: Vec<&str> = o
            .mounts
            .iter()
            .filter(|m| {
                !m.tmpfs
                    && m.owner.is_none()
                    && m.src
                        .as_deref()
                        .is_some_and(|s| s.starts_with("/data/vol/"))
            })
            .map(|m| m.dst.as_str())
            .collect();
        if dsts.is_empty() {
            continue;
        }
        let Ok(tree) = o.img.tree_view() else {
            continue;
        };
        let Some(found) = follow(&tree, &o.final_cmd, &o.workdir, &o.env) else {
            continue;
        };
        let text = |p: &str| -> String {
            tree.file(p)
                .map(|(_, b)| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default()
        };
        // Milestone 523 (tentative number): the folders that the scripts give to the user
        // before the switch need no `owner:`
        let scripts: Vec<String> = found.chain.iter().map(|p| text(p)).collect();
        let dsts: Vec<&str> = dsts
            .into_iter()
            .filter(|d| !given(&scripts, d, &o.workdir, &o.env))
            .collect();
        if dsts.is_empty() {
            continue;
        }
        let (passwd, group) = (text("/etc/passwd"), text("/etc/group"));
        let Some(nums) = numbers(&found.user, &passwd, &group) else {
            continue;
        };
        let (user, tool, line) = (&found.user, &found.tool, found.line);
        let path = found.chain.last().cloned().unwrap_or_default();
        let what = match found.chain.as_slice() {
            [_] => format!("its entrypoint {path}"),
            [first, .., _] => format!(
                "the script {path}, which its entrypoint {first} starts{},",
                if found.chain.len() > 2 {
                    format!(
                        " through {}",
                        found.chain[1..found.chain.len() - 1].join(" and ")
                    )
                } else {
                    String::new()
                }
            ),
            [] => continue,
        };
        out.push(format!(
            "services: {}: starts as root, and {what} {MARK} {user} ({nums}) with \
             {tool} (line {line}): its folders on the data disk ({}) start empty and owned by \
             root, which that user cannot write unless the script gives them to it. Give them to \
             the user, as a person's chown of a bind folder does before the first start: \
             `owner: \"{nums}\"` on each of these mounts",
            o.svc,
            dsts.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The switches of official images' entrypoints and of apps' scripts.
    #[test]
    fn the_user_that_an_entrypoint_switches_to() {
        let env = vec![("PATH".to_string(), "/usr/bin".to_string())];
        // PostgreSQL's (gosu) and Redis 7's (gosu with a test before it)
        let pg = "#!/usr/bin/env bash\nset -Eeo pipefail\n# exec gosu postgres in a comment\nif [ \"$(id -u)\" = '0' ]; then\n\tfind \"$PGDATA\" \\! -user postgres -exec chown postgres '{}' +\n\texec gosu postgres \"$BASH_SOURCE\" \"$@\"\nfi\n";
        assert_eq!(
            switch_of(pg, &env),
            Some(("postgres".into(), "gosu".into(), 6))
        );
        // Redis 8's (setpriv with its group)
        let rd = "#!/bin/sh\nset -e\nif [ \"$1\" = 'redis-server' -a \"$(id -u)\" = '0' ]; then\n\texec setpriv --reuid=redis --regid=redis --clear-groups -- \"$0\" \"$@\"\nfi\n";
        assert_eq!(
            switch_of(rd, &env),
            Some(("redis:redis".into(), "setpriv".into(), 4))
        );
        // su-exec with a variable that the script defaults, and one that the environment sets
        let app = "#!/bin/sh\n: \"${APP_USER:=app}\"\nchown -R \"$APP_USER\" /config\nexec su-exec \"$APP_USER\":\"${APP_GROUP:-app}\" /app/server \"$@\"\n";
        assert_eq!(
            switch_of(app, &[]),
            Some(("app:app".into(), "su-exec".into(), 4))
        );
        let set = vec![("APP_USER".to_string(), "1001".to_string())];
        assert_eq!(
            switch_of(app, &set),
            Some(("1001:app".into(), "su-exec".into(), 4))
        );
        // chpst, runuser and s6-setuidgid
        assert_eq!(
            switch_of("#!/bin/sh\nexec chpst -u git:git /app/gitea web\n", &[]).map(|x| x.0),
            Some("git:git".into())
        );
        assert_eq!(
            switch_of("#!/bin/bash\nexec runuser -u www-data -- php-fpm\n", &[]).map(|x| x.0),
            Some("www-data".into())
        );
        assert_eq!(
            switch_of("#!/bin/sh\nexec s6-setuidgid abc /app/run\n", &[]).map(|x| x.0),
            Some("abc".into())
        );
        // a switch to root, a user that stays a variable, and a message that names the tool
        assert_eq!(switch_of("#!/bin/sh\nexec gosu root \"$@\"\n", &[]), None);
        assert_eq!(
            switch_of("#!/bin/sh\nexec gosu \"$WHO\" \"$@\"\n", &[]),
            None
        );
        assert_eq!(
            switch_of("#!/bin/sh\necho 'run gosu redis to start'\n", &[]),
            None
        );
    }

    /// An image's tree in memory: path → text.
    struct Files(Vec<(&'static str, &'static str)>);

    impl Tree for Files {
        fn file(&self, p: &str) -> Option<crate::oci::ImageFile> {
            self.0
                .iter()
                .find(|(k, _)| *k == p)
                .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
        }
        fn matching(&self, pat: &str) -> Vec<String> {
            let parts: Vec<&str> = pat.split('/').collect();
            let mut v: Vec<String> = self
                .0
                .iter()
                .map(|(k, _)| k.to_string())
                .filter(|k| {
                    let ks: Vec<&str> = k.split('/').collect();
                    ks.len() == parts.len()
                        && ks.iter().zip(&parts).all(|(a, b)| *b == "*" || a == b)
                })
                .collect();
            v.sort();
            v
        }
    }

    /// Milestone 501 (tentative number): a switch in a script that the entrypoint starts. An
    /// init before the script (`tini --`, a program and no script), a supervisor that `exec "$@"`
    /// starts with the image's command (`s6-svscan /etc/s6`, whose service's `run` switches with
    /// a variable of the environment), a script that the entrypoint sources or runs, and one
    /// that a shell runs. Three levels down is too deep.
    #[test]
    fn a_switch_in_a_script_that_the_entrypoint_starts() {
        let env = vec![
            (
                "PATH".to_string(),
                "/usr/local/bin:/usr/bin:/bin".to_string(),
            ),
            ("USER".to_string(), "git".to_string()),
        ];
        // a key-value store's image: `tini -- entrypoint.sh dragonfly`
        let kv = Files(vec![
            ("/usr/bin/tini", "\u{7f}ELF\u{0}\u{0}"),
            (
                "/usr/local/bin/entrypoint.sh",
                "#!/bin/sh\nif [ \"$1\" = 'dragonfly' -a \"$(id -u)\" = '0' ]; then\n\tchown -R dfly .\n\texec setpriv --reuid=dfly --regid=dfly --clear-groups -- \"$0\" \"$@\"\nfi\nexec \"$@\"\n",
            ),
        ]);
        let f = follow(
            &kv,
            "tini -- entrypoint.sh dragonfly --logtostderr",
            "/data",
            &env,
        )
        .unwrap();
        assert_eq!(
            (f.user.as_str(), f.tool.as_str(), f.chain.as_slice()),
            (
                "dfly:dfly",
                "setpriv",
                &["/usr/local/bin/entrypoint.sh".to_string()][..]
            )
        );
        // a forge's image: its entrypoint runs a setup script, then `exec "$@"` with the
        // command `s6-svscan /etc/s6`; each service's run script sources its setup
        let forge = Files(vec![
            (
                "/usr/bin/entrypoint",
                "#!/bin/sh\nif [ -x /usr/local/bin/docker-setup.sh ]; then\n    /usr/local/bin/docker-setup.sh || { echo 'error'; exit 1; }\nfi\nif [ $# -gt 0 ]; then\n    exec \"$@\"\nelse\n    exec /usr/bin/s6-svscan /etc/s6\nfi\n",
            ),
            ("/usr/local/bin/docker-setup.sh", "#!/bin/bash\nmkdir -p /data/git\n"),
            ("/usr/bin/s6-svscan", "\u{7f}ELF\u{0}"),
            ("/etc/s6/openssh/run", "#!/bin/bash\nexec /usr/sbin/sshd -D\n"),
            (
                "/etc/s6/forge/run",
                "#!/bin/bash\n[[ -f ./setup ]] && source ./setup\npushd /app >/dev/null\nexec su-exec $USER /usr/local/bin/forge web\npopd\n",
            ),
            ("/etc/s6/forge/setup", "#!/bin/bash\nchown -R ${USER}:git /data/forge\n"),
        ]);
        let f = follow(
            &forge,
            "/usr/bin/entrypoint /usr/bin/s6-svscan /etc/s6",
            "/",
            &env,
        )
        .unwrap();
        assert_eq!(f.user, "git");
        assert_eq!(f.tool, "su-exec");
        assert_eq!(f.line, 4);
        assert_eq!(f.chain, vec!["/usr/bin/entrypoint", "/etc/s6/forge/run"]);
        // without a command, the script's own supervisor line
        let f = follow(&forge, "/usr/bin/entrypoint", "/", &env).unwrap();
        assert_eq!(f.chain, vec!["/usr/bin/entrypoint", "/etc/s6/forge/run"]);
        // a sourced script and a script that a shell runs, by variables of the script
        let app = Files(vec![
            (
                "/docker-entrypoint.sh",
                "#!/bin/sh\nset -e\nSCRIPTS=/opt/app/scripts\n. \"$SCRIPTS/env.sh\"\nexec sh \"$SCRIPTS/start.sh\" \"$@\"\n",
            ),
            ("/opt/app/scripts/env.sh", "#!/bin/sh\nexport APP_HOME=/opt/app\n"),
            (
                "/opt/app/scripts/start.sh",
                "#!/bin/sh\nchown -R app /var/lib/app\nexec gosu app /opt/app/bin/server \"$@\"\n",
            ),
        ]);
        let f = follow(&app, "/docker-entrypoint.sh server", "/", &env).unwrap();
        assert_eq!(f.user, "app");
        assert_eq!(
            f.chain,
            vec!["/docker-entrypoint.sh", "/opt/app/scripts/start.sh"]
        );
        // three levels below the entrypoint: not read
        let deep = Files(vec![
            ("/e.sh", "#!/bin/sh\nexec /a.sh\n"),
            ("/a.sh", "#!/bin/sh\nexec /b.sh\n"),
            ("/b.sh", "#!/bin/sh\nexec /c.sh\n"),
            ("/c.sh", "#!/bin/sh\nexec gosu app /bin/server\n"),
        ]);
        assert_eq!(follow(&deep, "/e.sh", "/", &env), None);
        assert_eq!(
            follow(&deep, "/a.sh", "/", &env).map(|f| f.chain.len()),
            Some(3)
        );
        // a shell's own command line is no script
        assert_eq!(
            follow(&app, "sh -c 'exec /docker-entrypoint.sh'", "/", &env),
            None
        );
        assert_eq!(
            shell_words("exec 'a b' \"c $D\" e\\ f"),
            vec!["exec", "a b", "c $D", "e f"]
        );
    }

    /// Milestone 523 (tentative number): the official database images give their data folder to
    /// their user before the switch; Dragonfly's entrypoint gives only its working directory.
    #[test]
    fn a_folder_that_the_script_gives_needs_no_owner() {
        let env = vec![("PGDATA".to_string(), "/var/lib/postgresql/data".to_string())];
        let pg = "#!/usr/bin/env bash\ndocker_create_db_directories() {\n\tmkdir -p \"$PGDATA\"\n\tif [ \"$user\" = '0' ]; then\n\t\tfind \"$PGDATA\" \\! -user postgres -exec chown postgres '{}' +\n\tfi\n}\nexec gosu postgres \"$BASH_SOURCE\" \"$@\"\n".to_string();
        assert!(given(
            std::slice::from_ref(&pg),
            "/var/lib/postgresql/data",
            "/",
            &env
        ));
        assert!(!given(&[pg], "/srv/other", "/", &env));
        let maria = "#!/bin/bash\nDATADIR=\"$(mysql_get_config 'datadir' \"$@\")\"\nfind \"$DATADIR\" \\! -user mysql -exec chown mysql: '{}' \\;\nexec gosu mysql \"$BASH_SOURCE\" \"$@\"\n".to_string();
        assert!(given(&[maria], "/var/lib/mysql", "/", &[]));
        let mongo = "#!/bin/bash\nif [ \"$(id -u)\" = '0' ]; then\n\tfind /data/configdb /data/db \\! -user mongodb -exec chown mongodb '{}' +\nfi\n".to_string();
        assert!(given(std::slice::from_ref(&mongo), "/data/db", "/", &[]));
        assert!(!given(&[mongo], "/data/dump", "/", &[]));
        let df = "#!/bin/sh\nif [ \"$1\" = 'dragonfly' -a \"$(id -u)\" = '0' ]; then\n\tchown -R dfly .\n\texec setpriv --reuid=dfly --regid=dfly --clear-groups -- \"$0\" \"$@\"\nfi\n".to_string();
        assert!(!given(
            std::slice::from_ref(&df),
            "/var/lib/dfly",
            "/data",
            &[]
        ));
        assert!(given(&[df], "/data/x", "/data", &[]));
        // a chown without -R gives the folder itself only; a comment gives nothing
        let one = "#!/bin/sh\nchown app /srv/app\n# chown -R app /var/lib\n".to_string();
        assert!(given(std::slice::from_ref(&one), "/srv/app", "/", &[]));
        assert!(!given(
            std::slice::from_ref(&one),
            "/srv/app/data",
            "/",
            &[]
        ));
        assert!(!given(&[one], "/var/lib/app", "/", &[]));
    }

    #[test]
    fn a_user_in_numbers() {
        let pw = "root:x:0:0:root:/root:/bin/bash\npostgres:x:999:999::/var/lib/postgresql:/bin/bash\nredis:x:999:1000::/home/redis:/usr/sbin/nologin\n";
        let gr = "root:x:0:\npostgres:x:999:\nredis:x:1000:\nwheel:x:10:\n";
        assert_eq!(numbers("postgres", pw, gr), Some("999:999".into()));
        assert_eq!(numbers("redis", pw, gr), Some("999:1000".into()));
        assert_eq!(numbers("redis:wheel", pw, gr), Some("999:10".into()));
        assert_eq!(numbers("1001", pw, gr), Some("1001:1001".into()));
        assert_eq!(numbers("1001:0", pw, gr), Some("1001:0".into()));
        assert_eq!(numbers("nobody", pw, gr), None);
        assert_eq!(numbers("redis:nogroup", pw, gr), None);
    }
}
