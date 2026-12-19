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
        let prog = o
            .final_cmd
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c| c == '\'' || c == '"')
            .to_string();
        if prog.is_empty() {
            continue;
        }
        let cands: Vec<String> = if prog.starts_with('/') {
            vec![prog.clone()]
        } else if prog.contains('/') {
            vec![format!("{}/{prog}", o.workdir.trim_end_matches('/'))]
        } else {
            let path = o
                .env
                .iter()
                .rev()
                .find(|(k, _)| k == "PATH")
                .map(|(_, v)| v.as_str())
                .unwrap_or("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
            path.split(':')
                .filter(|d| d.starts_with('/'))
                .map(|d| format!("{}/{prog}", d.trim_end_matches('/')))
                .collect()
        };
        let mut want = cands.clone();
        want.push("/etc/passwd".into());
        want.push("/etc/group".into());
        let Ok(files) = o.img.read_files(&want, MAX_SCRIPT) else {
            continue;
        };
        let text = |i: usize| -> String {
            files
                .get(i)
                .and_then(|f| f.as_ref())
                .map(|(_, b)| String::from_utf8_lossy(b).to_string())
                .unwrap_or_default()
        };
        let Some((path, script)) = files[..cands.len()].iter().flatten().next() else {
            continue;
        };
        if !script.starts_with(b"#!") || script.iter().take(4096).any(|b| *b == 0) {
            continue;
        }
        let script = String::from_utf8_lossy(script).to_string();
        let Some((user, tool, line)) = switch_of(&script, &o.env) else {
            continue;
        };
        let (passwd, group) = (text(cands.len()), text(cands.len() + 1));
        let Some(nums) = numbers(&user, &passwd, &group) else {
            continue;
        };
        out.push(format!(
            "services: {}: starts as root, and its entrypoint {path} {MARK} {user} ({nums}) with \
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
