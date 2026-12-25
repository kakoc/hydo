//! Compose variable interpolation and env files (hydo_compose.py's `Interp` and
//! `parse_env_file`).

use crate::pyval::{pstr, Y};
use crate::{ComposeError, Warn};
use hydo_manifest::py;

/// Python's `str.splitlines()`.
pub fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((pos, c)) = it.next() {
        if matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            out.push(&s[start..pos]);
            let mut next = pos + c.len_utf8();
            if c == '\r' {
                if let Some(&(_, '\n')) = it.peek() {
                    it.next();
                    next += 1;
                }
            }
            start = next;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Read a text file as Python's `open(p, encoding="utf-8").read()` (universal newlines).
pub fn read_text(p: &str) -> Result<String, ComposeError> {
    let b = std::fs::read(p).map_err(|e| ComposeError::os(e, p))?;
    let s = String::from_utf8(b).map_err(|_| {
        ComposeError(format!(
            "{p}: 'utf-8' codec can't decode the file (not UTF-8 text)"
        ))
    })?;
    Ok(if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s
    })
}

/// A Docker/Compose env file: KEY=VALUE lines, # comments, optional `export `, quotes stripped.
/// Returns the values in order and the keys that have no `=`.
///
/// Milestone 535 (tentative number): with each value, whether Compose uses it literally, a
/// value in single quotes (`VAR='${OTHER}'` is the text `${OTHER}`). Compose interpolates the
/// others, unquoted and in double quotes ([`expand_env_value`]). A literal `$` is `$$` in the
/// values, as [`Interp::sub`] keeps it: each `$` of a value in single quotes, and `\$` in double
/// quotes.
#[allow(clippy::type_complexity)]
pub fn parse_env_file(
    path: &str,
    required: bool,
) -> Result<(Vec<(String, String, bool)>, Vec<String>), ComposeError> {
    if !std::path::Path::new(path).is_file() {
        if required {
            return Err(ComposeError(format!("env file {path} does not exist")));
        }
        return Ok((Vec::new(), Vec::new()));
    }
    let text = read_text(path)?;
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let mut bare = Vec::new();
    for ln in splitlines(&text) {
        let mut s = py::strip(ln);
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if let Some(r) = s.strip_prefix("export ") {
            s = py::lstrip(r);
        }
        let (k, v) = match s.split_once('=') {
            Some((k, v)) => (py::strip(k).to_string(), v),
            None => {
                bare.push(py::strip(s).to_string());
                continue;
            }
        };
        let mut v = py::strip(v).to_string();
        let cs: Vec<char> = v.chars().collect();
        let mut literal = false;
        if cs.len() >= 2 && cs[0] == cs[cs.len() - 1] && (cs[0] == '\'' || cs[0] == '"') {
            v = cs[1..cs.len() - 1].iter().collect();
            // the original line's value part decides (as the Python did)
            let orig = py::strip(ln);
            let after = orig.split_once('=').map(|x| x.1).unwrap_or("");
            if py::strip(after).starts_with('"') {
                v = v
                    .replace("\\n", "\n")
                    .replace("\\\"", "\"")
                    .replace("\\$", "$$");
            } else {
                literal = true;
                v = v.replace('$', "$$");
            }
        } else if let Some(i) = v.find(" #") {
            v = py::rstrip(&v[..i]).to_string();
        }
        if let Some(e) = out.iter_mut().find(|(x, _, _)| *x == k) {
            e.1 = v;
            e.2 = literal;
        } else {
            out.push((k, v, literal));
        }
    }
    Ok((out, bare))
}

/// Compose variable interpolation: $VAR ${VAR} ${VAR:-d} ${VAR-d} ${VAR:?e} ${VAR?e} ${VAR:+r}
/// ${VAR+r}; $$ is a literal $ (kept as $$ here, unescaped where Compose unescapes).
pub struct Interp {
    pub env: Vec<(String, String)>,
    pub shell: Vec<(String, String)>,
    pub use_env: bool,
    used_shell: Vec<String>,
    /// Milestone 479 (tentative number): the texts that may say how a secret is made (the
    /// Compose file with its comments, the README, the example `.env`), for [`secret_form`].
    pub docs: Vec<String>,
    /// Milestone 499 (tentative number): the Compose file's database service, for a required
    /// database URL that no `.env` sets: (scheme, service, port, the user's, the password's and
    /// the database's texts as the Compose file writes them, each with its default).
    pub database: Option<DbHint>,
    /// The test values that required variables got, so that each variable has one value.
    filled: Vec<(String, String)>,
    /// Milestone 543 (tentative number): the variables that nothing sets (or that are empty)
    /// whose empty value the Compose file itself shows to break a service ([`needed_vars`]).
    /// [`Interp::plan_needs`] fills it before the walk, so that every use of a name, also one
    /// above the use that needs it, gets the one test value.
    pub needs: Vec<Need>,
    /// Milestone 543 (tentative number): the values that this import made up for variables that
    /// nothing sets: each name, its value, and why, once per name, for `hydo onboard`'s line.
    pub made: Vec<(String, String, String)>,
}

/// Milestone 543 (tentative number): a variable whose empty value the Compose file shows to
/// break a service, and why ([`needed_vars`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub name: String,
    pub why: String,
    /// The value is a host name (a URL's host, or the argument of an option named like one).
    pub host: bool,
    /// The need is a required form (`${NAME:?...}`), whose value Milestone 499's rules make.
    pub required: bool,
}

/// Milestone 543 (tentative number): a reference to a variable in a text, as [`Interp::sub`]
/// reads it: the name, the form (`""`, `-`, `:-`, `?`, `:?`, `+`, `:+`), the text after the
/// form (a default, an error or a replacement), and where it starts and ends, in characters.
#[derive(Clone, Debug, PartialEq)]
pub struct VarRef {
    pub name: String,
    pub op: String,
    pub arg: String,
    pub start: usize,
    pub end: usize,
}

/// Milestone 543 (tentative number): the references to variables in `s`, each `$$` skipped, as
/// [`Interp::sub`] finds them. A reference inside another's default is not listed; the caller
/// reads the default with this function again.
pub fn var_refs(s: &str) -> Vec<VarRef> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] != '$' {
            i += 1;
            continue;
        }
        match cs.get(i + 1) {
            Some('$') => i += 2,
            Some('{') if cs[i + 2..].contains(&'}') => {
                let mut depth = 0usize;
                let mut end = None;
                let mut j = i + 2;
                while j < cs.len() {
                    if cs[j] == '$' && cs.get(j + 1) == Some(&'{') {
                        depth += 1;
                        j += 2;
                        continue;
                    }
                    if cs[j] == '}' {
                        if depth == 0 {
                            end = Some(j);
                            break;
                        }
                        depth -= 1;
                    }
                    j += 1;
                }
                let end = end
                    .unwrap_or_else(|| i + 2 + cs[i + 2..].iter().position(|&c| c == '}').unwrap());
                let body: Vec<char> = cs[i + 2..end].to_vec();
                let mut n = 0;
                while n < body.len()
                    && (body[n].is_ascii_alphabetic()
                        || body[n] == '_'
                        || (n > 0 && body[n].is_ascii_digit()))
                {
                    n += 1;
                }
                let name: String = body[..n].iter().collect();
                let rest: String = body[n..].iter().collect();
                let op = [":-", ":?", ":+", "-", "?", "+"]
                    .into_iter()
                    .find(|o| rest.starts_with(o));
                let ok = match op {
                    Some(_) => true,
                    None => rest.is_empty() || rest == "\n",
                };
                if n > 0 && ok {
                    let op = op.unwrap_or("");
                    out.push(VarRef {
                        name,
                        op: op.to_string(),
                        arg: rest[op.len()..].to_string(),
                        start: i,
                        end: end + 1,
                    });
                }
                i = end + 1;
            }
            Some(&c) if c.is_ascii_alphabetic() || c == '_' => {
                let mut j = i + 1;
                while j < cs.len() && (cs[j].is_ascii_alphanumeric() || cs[j] == '_') {
                    j += 1;
                }
                out.push(VarRef {
                    name: cs[i + 1..j].iter().collect(),
                    op: String::new(),
                    arg: String::new(),
                    start: i,
                    end: j,
                });
                i = j;
            }
            _ => i += 1,
        }
    }
    out
}

/// The names that a service's command checks for an empty value and stops on, as a shell reads
/// them in a Compose file (`$$` is one `$`): `[ -z "$$NAME" ]`, `-z $${NAME}`, `$${NAME:?...}`.
fn checked_names(cmd: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let name_at = |t: &str| -> String {
        t.chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect()
    };
    for (at, _) in cmd.match_indices("-z") {
        let t = cmd[at + 2..].trim_start().trim_start_matches(['"', '\'']);
        let Some(t) = t.strip_prefix("$$") else {
            continue;
        };
        let n = name_at(t.strip_prefix('{').unwrap_or(t));
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    for (at, _) in cmd.match_indices("$${") {
        let t = &cmd[at + 3..];
        let n = name_at(t);
        let after = &t[n.len()..];
        if !n.is_empty() && (after.starts_with(":?") || after.starts_with('?')) && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

/// Every text of a Compose document with where it is (`compose.services.app.command`).
fn texts<'a>(x: &'a Y, wh: &str, out: &mut Vec<(String, &'a str)>) {
    match x {
        Y::Str(s) => out.push((wh.to_string(), s)),
        Y::Seq(v) => v.iter().for_each(|y| texts(y, wh, out)),
        Y::Map(m) => {
            for (k, v) in m {
                texts(v, &format!("{wh}.{}", pstr(k)), out);
            }
        }
        _ => {}
    }
}

/// Each reference of `s` with the text it is in, and the references inside defaults.
fn each_ref(s: &str, f: &mut dyn FnMut(&VarRef, &[char])) {
    let cs: Vec<char> = s.chars().collect();
    for r in var_refs(s) {
        f(&r, &cs);
        if !r.arg.is_empty() {
            each_ref(&r.arg, f);
        }
    }
}

/// A use whose value is empty when nothing sets the variable: no default, or an empty one.
fn empty_able(r: &VarRef) -> bool {
    matches!(r.op.as_str(), "" | "-" | ":-") && r.arg.is_empty()
}

/// Milestone 543 (tentative number): the variables whose empty value the Compose file itself
/// shows to break a service, among the names for which `blank` says that nothing sets them (or
/// that they are empty). Docker Compose gives such a variable an empty value and the service
/// stops; the project's guide has a person set it (DocuSeal's `HOST=your-domain-name.com docker
/// compose up`). A use needs a value when it is
/// - required: `${NAME:?...}` or `${NAME?...}`, anywhere in the file;
/// - the argument of an option in a service's `command:` or `entrypoint:`, the whole word after
///   `--from` (`caddy reverse-proxy --from $HOST --to app:3000`: an empty value makes `--to`
///   the argument of `--from`);
/// - the host of a URL (`http://${HOST}:8080`, `postgres://u:p@${DB_HOST}/db`);
/// - the value of an environment variable that the service's own command checks and stops on
///   (`[ -z "$$AUTHZED_DATABASE_PASSWORD" ]` and `exit 1`, Formbricks' bootstrap of SpiceDB's
///   database), when that variable is `${NAME}` or `${NAME:-}`.
///
/// A use with a default that is not empty needs nothing. The first reason of each name is kept.
pub fn needed_vars(doc: &Y, blank: &dyn Fn(&str) -> bool) -> Vec<Need> {
    let mut out: Vec<Need> = Vec::new();
    let mut add = |name: &str, why: String, host: bool| {
        if blank(name) && !out.iter().any(|n| n.name == name) {
            out.push(Need {
                name: name.to_string(),
                required: why.ends_with("...})"),
                why,
                host,
            });
        }
    };
    // required forms and URL hosts, in every text of the file
    let mut all = Vec::new();
    texts(doc, "compose", &mut all);
    for (wh, s) in &all {
        each_ref(s, &mut |r, cs| {
            if r.op.contains('?') {
                add(
                    &r.name,
                    format!("{wh} requires it (${{{}{}...}})", r.name, r.op),
                    false,
                );
                return;
            }
            if !empty_able(r) {
                return;
            }
            let before: String = cs[..r.start].iter().collect();
            let host_end = cs
                .get(r.end)
                .is_none_or(|c| matches!(c, ':' | '/' | '?' | '"' | '\'' | ' '));
            if host_end
                && (before.ends_with("://") || (before.ends_with('@') && before.contains("://")))
            {
                add(&r.name, format!("{wh} uses it as the host of a URL"), true);
            }
        });
    }
    // the services' commands: options' arguments, and the variables that a command checks
    let Some(Y::Map(svcs)) = doc.get("services") else {
        return out;
    };
    for (sk, s) in svcs {
        let svc = pstr(sk);
        for key in ["entrypoint", "command"] {
            let words: Vec<String> = match s.get(key) {
                Some(Y::Str(t)) => t.split_whitespace().map(str::to_string).collect(),
                Some(Y::Seq(v)) => v.iter().map(pstr).collect(),
                _ => continue,
            };
            for (i, wd) in words.iter().enumerate() {
                let bare = wd.trim_matches(['"', '\'']);
                let refs = var_refs(bare);
                let [r] = refs.as_slice() else {
                    continue;
                };
                let prev = if i > 0 { words[i - 1].as_str() } else { "" };
                if r.start == 0
                    && r.end == bare.chars().count()
                    && empty_able(r)
                    && prev.starts_with('-')
                    && prev.len() > 1
                    && !prev.contains('=')
                {
                    let host = ["host", "from", "domain", "addr", "server"]
                        .iter()
                        .any(|h| prev.to_ascii_lowercase().contains(h))
                        || ["HOST", "DOMAIN"]
                            .iter()
                            .any(|h| r.name.to_ascii_uppercase().contains(h));
                    add(
                        &r.name,
                        format!("the {key} of the service {svc} passes it to {prev}, and an empty value takes the option's argument away"),
                        host,
                    );
                }
            }
            let joined = words.join(" ");
            let env = s.getn("environment");
            for checked in checked_names(&joined) {
                let raw = match env {
                    Y::Map(m) => m
                        .iter()
                        .find(|(k, _)| pstr(k) == checked)
                        .and_then(|(_, v)| v.as_str().map(str::to_string)),
                    Y::Seq(v) => v.iter().find_map(|x| {
                        x.as_str()?
                            .split_once('=')
                            .filter(|(k, _)| k.trim() == checked)
                            .map(|(_, v)| v.to_string())
                    }),
                    _ => None,
                };
                for r in raw.iter().flat_map(|t| var_refs(t)) {
                    if empty_able(&r) {
                        add(
                            &r.name,
                            format!(
                                "the {key} of the service {svc} stops when its {checked} is empty"
                            ),
                            false,
                        );
                    }
                }
            }
        }
    }
    out
}

/// A database service of the Compose file (Milestone 499, tentative number).
#[derive(Clone, Debug)]
pub struct DbHint {
    pub scheme: &'static str,
    pub service: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub db: String,
}

/// Milestone 499 (tentative number): the test value of a required variable that is no secret
/// and that no `.env` sets, by its name: a user's or a database's name `hydo`, a password, an
/// address, a URL of this machine, or the word `hydo`. A database URL comes from the Compose
/// file's database service ([`Interp::database`]) instead.
pub fn test_value(k: &str) -> String {
    let up = k.to_ascii_uppercase();
    let last = up.rsplit('_').next().unwrap_or("");
    if matches!(last, "PASSWORD" | "PASS" | "PASSWD" | "PWD") {
        return "hydo-test-password".into();
    }
    if up.ends_with("_ADDRESS") || up.ends_with("EMAIL") || up.ends_with("_MAIL") {
        return "hydo@example.com".into();
    }
    if last == "URL" || last == "URI" || up.ends_with("_ORIGIN") {
        return "http://localhost".into();
    }
    if last == "PORT" {
        return "80".into();
    }
    if last == "HOST" || last == "HOSTNAME" {
        return "localhost".into();
    }
    "hydo".into()
}

fn lookup<'a>(v: &'a [(String, String)], k: &str) -> Option<&'a String> {
    v.iter().find(|(x, _)| x == k).map(|(_, v)| v)
}

impl Interp {
    pub fn new(env: Vec<(String, String)>, shell: Vec<(String, String)>, use_env: bool) -> Interp {
        Interp {
            env,
            shell,
            use_env,
            used_shell: Vec::new(),
            docs: Vec::new(),
            database: None,
            filled: Vec::new(),
            needs: Vec::new(),
            made: Vec::new(),
        }
    }

    /// Milestone 543 (tentative number): whether nothing sets `k`, or it is empty, as
    /// [`Interp::get`] would find it (without its warnings).
    pub fn blank(&self, k: &str) -> bool {
        let shell = if self.use_env {
            lookup(&self.shell, k)
        } else {
            None
        };
        shell
            .or_else(|| lookup(&self.env, k))
            .is_none_or(|v| v.is_empty())
    }

    /// Milestone 543 (tentative number): [`Interp::needs`] from the whole Compose file, before
    /// [`Interp::walk`].
    pub fn plan_needs(&mut self, doc: &Y) {
        let needs = needed_vars(doc, &|k| self.blank(k));
        self.needs = needs;
    }

    /// Milestone 543 (tentative number): a made-up value, once per name.
    fn note_made(&mut self, k: &str, v: &str, why: &str) {
        if !self.made.iter().any(|(x, _, _)| x == k) {
            self.made
                .push((k.to_string(), v.to_string(), why.to_string()));
        }
    }

    /// Milestone 499 (tentative number): the value of a required variable `k` that is no
    /// secret and that no `.env` sets (Documenso's production file requires `POSTGRES_USER`,
    /// `NEXT_PRIVATE_DATABASE_URL` and others, which its guide has a person write into `.env`).
    /// A database URL points at the Compose file's database service with that service's own
    /// user, password and database; any other variable gets [`test_value`]. Each variable keeps
    /// its first value.
    ///
    /// Milestone 543 (tentative number): with `need`, a variable whose empty value the Compose
    /// file shows to break a service ([`needed_vars`]): the same value, and a host name
    /// (`localhost`) where the use is a host's.
    fn fill_required(
        &mut self,
        k: &str,
        wh: &str,
        need: Option<Need>,
        w: &mut Warn,
    ) -> Result<String, ComposeError> {
        if let Some((_, v)) = self.filled.iter().find(|(x, _)| x == k) {
            return Ok(v.clone());
        }
        let up = k.to_ascii_uppercase();
        let db_url = (up.contains("DATABASE") || up.contains("DB"))
            && (up.ends_with("URL") || up.ends_with("URI"));
        let mut how = String::from("a test value");
        let v = match self.database.clone().filter(|_| db_url) {
            Some(d) => {
                // the database service's texts, which may name required variables too
                self.filled.push((k.to_string(), String::new()));
                let user = self.sub(&d.user, wh, w)?;
                let pw = self.sub(&d.password, wh, w)?;
                let db = self.sub(&d.db, wh, w)?;
                let db = if db.is_empty() { user.clone() } else { db };
                self.filled.retain(|(x, _)| x != k);
                how = format!("the URL of the service {}", d.service);
                if pw.is_empty() {
                    format!("{}://{user}@{}:{}/{db}", d.scheme, d.service, d.port)
                } else {
                    format!("{}://{user}:{pw}@{}:{}/{db}", d.scheme, d.service, d.port)
                }
            }
            None if need.as_ref().is_some_and(|n| n.host) => {
                how = String::from("a host name of the guest");
                "localhost".into()
            }
            None if need.as_ref().is_some_and(|n| !n.required) && !own_secret_name(k) => {
                match documented_value(k, &self.docs) {
                    Some(d) => {
                        how = String::from("the value that the documentation gives");
                        d
                    }
                    None => test_value_of_use(k),
                }
            }
            None if own_secret_name(k) => {
                let (s, h) = documented_secret(k, None, &self.docs);
                how = format!("a test secret{h}");
                s
            }
            None => test_value(k),
        };
        match &need {
            Some(n) => w.warn(
                "interpolation",
                format!("{wh}: ${{{k}}} is not set, and {}; it became {how}, {v}, one value in every service that uses it (the guide has a person write it into .env)", n.why),
            ),
            None => w.warn(
                "interpolation",
                format!("{wh}: ${{{k}}} is required and not set (no .env sets it); it became {how}, {v} (the guide has a person write it into .env)"),
            ),
        }
        let why = need
            .map(|n| n.why)
            .unwrap_or_else(|| format!("{wh} requires it"));
        self.note_made(k, &v, &why);
        self.filled.push((k.to_string(), v.clone()));
        Ok(v)
    }

    pub fn get(&mut self, k: &str, w: &mut Warn) -> Option<String> {
        if self.use_env {
            if let Some(v) = lookup(&self.shell, k) {
                return Some(v.clone());
            }
        }
        if let Some(v) = lookup(&self.env, k).cloned() {
            if let Some(sv) = lookup(&self.shell, k) {
                if *sv != v && !self.used_shell.iter().any(|x| x == k) {
                    self.used_shell.push(k.to_string());
                    w.warn("interpolation", format!("${{{k}}} is also set in your shell environment; Compose would use the shell's value, hydo-compose used the .env value (pass --use-env to follow Compose)"));
                }
            }
            return Some(v);
        }
        if lookup(&self.shell, k).is_some() && !self.used_shell.iter().any(|x| x == k) {
            self.used_shell.push(k.to_string());
            w.warn("interpolation", format!("${{{k}}} is set only in your shell environment; it was NOT used (the manifest must not depend on who runs the importer). Put it in .env or pass --use-env"));
        }
        None
    }

    /// Milestone 535 (tentative number): a value of an env file as Compose reads it. A value in
    /// single quotes (`literal`) stays as written. Any other has its `${VAR}`, `${VAR:-default}`
    /// and the other forms of [`Interp::sub`] replaced from the variables of [`Interp::env`],
    /// which the caller fills with the lines above it, and from the shell's as [`Interp::get`]
    /// takes them (Compose takes the shell's first; hydo only with `--use-env`). Novu's
    /// `.env.example` builds `MONGO_URL=mongodb://${MONGO_INITDB_ROOT_USERNAME}:...@mongodb`
    /// and `API_ROOT_URL=${HOST_NAME}:3000` so; before, the services got the text `${...}`. A
    /// value that Compose would refuse (`${` without a name) stays as written, with a warning.
    pub fn expand_env_value(&mut self, v: &str, literal: bool, wh: &str, w: &mut Warn) -> String {
        if literal || !v.contains('$') {
            return v.to_string();
        }
        match self.sub(v, wh, w) {
            Ok(x) => x,
            Err(e) => {
                w.warn(
                    "interpolation",
                    format!("{}; the value was kept as written", e.0),
                );
                v.to_string()
            }
        }
    }

    pub fn sub(&mut self, s: &str, wh: &str, w: &mut Warn) -> Result<String, ComposeError> {
        let cs: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < cs.len() {
            if cs[i] != '$' {
                out.push(cs[i]);
                i += 1;
                continue;
            }
            match cs.get(i + 1) {
                Some('$') => {
                    out.push_str("$$");
                    i += 2;
                }
                Some('{') if cs[i + 2..].contains(&'}') => {
                    // Milestone 499 (tentative number): the brace that closes this one, past
                    // a nested `${...}` in a default (Documenso's
                    // `${NEXT_PRIVATE_DIRECT_DATABASE_URL:-${NEXT_PRIVATE_DATABASE_URL}}`), as
                    // Compose reads it; before, the default kept the text `${NEXT_PRIVATE_...`
                    let mut depth = 0usize;
                    let mut end = None;
                    let mut j = i + 2;
                    while j < cs.len() {
                        if cs[j] == '$' && cs.get(j + 1) == Some(&'{') {
                            depth += 1;
                            j += 2;
                            continue;
                        }
                        if cs[j] == '}' {
                            if depth == 0 {
                                end = Some(j);
                                break;
                            }
                            depth -= 1;
                        }
                        j += 1;
                    }
                    let end = end.unwrap_or_else(|| {
                        i + 2 + cs[i + 2..].iter().position(|&c| c == '}').unwrap()
                    });
                    let body: String = cs[i + 2..end].iter().collect();
                    out.push_str(&self.one(&body, wh, w)?);
                    i = end + 1;
                }
                Some(&c) if c.is_ascii_alphabetic() || c == '_' => {
                    let mut j = i + 1;
                    while j < cs.len() && (cs[j].is_ascii_alphanumeric() || cs[j] == '_') {
                        j += 1;
                    }
                    let name: String = cs[i + 1..j].iter().collect();
                    out.push_str(&self.one(&name, wh, w)?);
                    i = j;
                }
                _ => {
                    out.push('$');
                    i += 1;
                }
            }
        }
        Ok(out)
    }

    fn one(&mut self, body: &str, wh: &str, w: &mut Warn) -> Result<String, ComposeError> {
        // ^([A-Za-z_][A-Za-z0-9_]*)(?:(:?[-?+])(.*))?$  (re.S; $ also before a final newline)
        let cs: Vec<char> = body.chars().collect();
        let ok_first = cs
            .first()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_');
        let mut j = 0;
        if ok_first {
            j = 1;
            while j < cs.len() && (cs[j].is_ascii_alphanumeric() || cs[j] == '_') {
                j += 1;
            }
        }
        let k: String = cs[..j].iter().collect();
        let rest: String = cs[j..].iter().collect();
        let (op, arg) = if !ok_first {
            (None, String::new())
        } else if rest.is_empty() || rest == "\n" {
            (Some(""), String::new())
        } else if let Some(a) = rest.strip_prefix(":-") {
            (Some(":-"), a.to_string())
        } else if let Some(a) = rest.strip_prefix(":?") {
            (Some(":?"), a.to_string())
        } else if let Some(a) = rest.strip_prefix(":+") {
            (Some(":+"), a.to_string())
        } else if let Some(a) = rest.strip_prefix('-') {
            (Some("-"), a.to_string())
        } else if let Some(a) = rest.strip_prefix('?') {
            (Some("?"), a.to_string())
        } else if let Some(a) = rest.strip_prefix('+') {
            (Some("+"), a.to_string())
        } else {
            (None, String::new())
        };
        let Some(op) = op else {
            return Err(ComposeError(format!(
                "{wh}: invalid interpolation ${{{body}}}"
            )));
        };
        // a required variable that got a test value earlier keeps it (Milestone 499)
        let v = self.get(&k, w).or_else(|| {
            self.filled
                .iter()
                .find(|(x, v)| *x == k && !v.is_empty())
                .map(|(_, v)| v.clone())
        });
        // Milestone 543 (tentative number): a variable that nothing sets, or that is empty, whose
        // empty value the Compose file shows to break a service, gets one test value in every
        // use without a default (DocuSeal's `--from $HOST`, Formbricks' password of SpiceDB's
        // database in three services)
        if v.as_deref().is_none_or(str::is_empty) && matches!(op, "" | "-" | ":-") {
            if let Some(n) = self.needs.iter().find(|n| n.name == k).cloned() {
                let d = if op.is_empty() {
                    String::new()
                } else {
                    self.sub(&arg, wh, w)?
                };
                if d.is_empty() {
                    return self.fill_required(&k, wh, Some(n), w);
                }
            }
        }
        if op.is_empty() {
            return Ok(match v {
                None if secret_name(&k) => {
                    // Milestone 437 (tentative number): Twenty's server stops without its
                    // ENCRYPTION_KEY, which its guide has a person generate. Milestone 479
                    // (tentative number): in the form that the documentation names
                    let (s, how) = documented_secret(&k, None, &self.docs);
                    w.warn(
                        "interpolation",
                        format!(
                            "{wh}: ${{{k}}} is not set; it became the test secret {s}{how} (the guide has a person generate one, and an empty one stops the program)"
                        ),
                    );
                    self.note_made(&k, &s, &format!("{wh} uses it, and it names a secret"));
                    s
                }
                None => {
                    w.warn(
                        "interpolation",
                        format!(
                            "{wh}: ${{{k}}} is not set; it became an empty string (as in Compose)"
                        ),
                    );
                    String::new()
                }
                Some(v) => v,
            });
        }
        let unset = match &v {
            None => true,
            Some(s) => op.starts_with(':') && s.is_empty(),
        };
        match op.chars().last() {
            Some('-') => {
                if unset {
                    self.sub(&arg, wh, w)
                } else {
                    Ok(v.unwrap_or_default())
                }
            }
            Some('?') if unset && secret_name(&k) => {
                // Milestone 479 (tentative number): a secret that the Compose file requires
                // (`${APP_SECRET:?Set APP_SECRET in your .env file}`, Umami's) and that no `.env`
                // sets gets the test secret, as an unset `${APP_SECRET}` does since Milestone 437
                let (s, how) = documented_secret(&k, None, &self.docs);
                w.warn(
                    "interpolation",
                    format!(
                        "{wh}: ${{{k}}} is required and not set ({}); it became the test secret {s}{how} (the guide has a person generate one)",
                        if arg.is_empty() { "no .env sets it" } else { arg.as_str() }
                    ),
                );
                self.note_made(&k, &s, &format!("{wh} requires it"));
                Ok(s)
            }
            Some('?') => {
                if unset {
                    self.fill_required(&k, wh, None, w)
                } else {
                    Ok(v.unwrap_or_default())
                }
            }
            _ => {
                if unset {
                    Ok(String::new())
                } else {
                    self.sub(&arg, wh, w)
                }
            }
        }
    }

    /// Interpolate every string of the document (keys are kept as they are).
    pub fn walk(&mut self, x: &Y, wh: &str, w: &mut Warn) -> Result<Y, ComposeError> {
        Ok(match x {
            Y::Str(s) => Y::Str(self.sub(s, wh, w)?),
            Y::Seq(v) => Y::Seq(
                v.iter()
                    .map(|y| self.walk(y, wh, w))
                    .collect::<Result<_, _>>()?,
            ),
            Y::Map(m) => {
                let mut out = Y::Map(Vec::new());
                for (k, v) in m {
                    let nv = self.walk(v, &format!("{wh}.{}", pstr(k)), w)?;
                    out.set(k.clone(), nv);
                }
                out
            }
            other => other.clone(),
        })
    }
}

/// Milestone 437 (tentative number): a variable that names an application's own secret
/// (`ENCRYPTION_KEY`, `SECRET_KEY_BASE`, `APP_SECRET`, `JWT_SECRET`), not a key of another
/// service (`STRIPE_SECRET_KEY`, `AWS_SECRET_ACCESS_KEY`) or an earlier key
/// (`FALLBACK_ENCRYPTION_KEY`), whose program would then turn something on or off.
pub fn secret_name(k: &str) -> bool {
    const OWN: &[&str] = &[
        "ENCRYPTION_KEY",
        "SECRET_KEY",
        "SECRET_KEY_BASE",
        "APP_SECRET",
        "APP_KEY",
        "JWT_SECRET",
        "SESSION_SECRET",
        "COOKIE_SECRET",
        "AUTH_SECRET",
        "SIGNING_KEY",
        "MASTER_KEY",
    ];
    const OTHERS: &[&str] = &[
        "FALLBACK",
        "OLD",
        "PREVIOUS",
        "ROTATION",
        "STRIPE",
        "AWS",
        "S3",
        "SMTP",
        "GOOGLE",
        "MICROSOFT",
        "AZURE",
        "GITHUB",
        "GITLAB",
        "SLACK",
        "TWITTER",
        "FB",
        "FACEBOOK",
        "SENTRY",
        "MAILGUN",
        "OPENAI",
        "OAUTH",
        "CLIENT",
        "RECAPTCHA",
        "TURNSTILE",
        "VAPID",
        "PUSH",
    ];
    let k = k.to_ascii_uppercase();
    OWN.iter().any(|o| {
        k == *o
            || k.strip_suffix(o).is_some_and(|pre| {
                pre.ends_with('_') && !pre.split('_').any(|w| OTHERS.contains(&w))
            })
    })
}

/// The fixed test value of a secret variable: the same for every import, letters, digits and
/// dashes, 48 characters or more.
pub fn test_secret(k: &str) -> String {
    format!(
        "hydo-test-secret-{}-0123456789abcdef0123456789abcdef",
        k.to_ascii_lowercase().replace('_', "-")
    )
}

/// Milestone 479 (tentative number): a variable that holds a secret of the application itself:
/// [`secret_name`], or a name that ends in `SECRET`, `_KEY`, `_TOKEN`, `_SALT` or `_PEPPER`
/// without a word of another service's key (`STRIPE`, `AWS`, `SMTP`, [`secret_name`]'s list), a
/// public key or a client's id. A password is not one: its placeholder works as a password, and
/// another service often holds the same value (a database's URL).
pub fn own_secret_name(k: &str) -> bool {
    if secret_name(k) {
        return true;
    }
    let up = k.to_ascii_uppercase();
    let words: Vec<&str> = up.split('_').filter(|w| !w.is_empty()).collect();
    let Some(last) = words.last() else {
        return false;
    };
    const FOREIGN: &[&str] = &[
        "STRIPE",
        "AWS",
        "S3",
        "SMTP",
        "MAIL",
        "GOOGLE",
        "MICROSOFT",
        "AZURE",
        "GITHUB",
        "GITLAB",
        "SLACK",
        "TWITTER",
        "FB",
        "FACEBOOK",
        "SENTRY",
        "MAILGUN",
        "OPENAI",
        "OAUTH",
        "CLIENT",
        "RECAPTCHA",
        "TURNSTILE",
        "VAPID",
        "PUSH",
        "PUBLIC",
        "PUB",
        "ID",
        "LICENSE",
        "API",
        "ANTHROPIC",
        "GEMINI",
        "MAPBOX",
        "SENDGRID",
        "TWILIO",
        "OIDC",
        "SAML",
        "LDAP",
        "SSO",
        "FALLBACK",
        "OLD",
        "PREVIOUS",
        "ROTATION",
        "FILE",
        "PATH",
        "DIR",
        "URL",
    ];
    matches!(*last, "SECRET" | "KEY" | "TOKEN" | "SALT" | "PEPPER")
        && words.len() >= 2
        && !words.iter().any(|w| FOREIGN.contains(w))
}

/// Milestone 543 (tentative number): the value that the project's texts give the variable `k`
/// (`K=value` or `K: value` in the README, the Compose file's comments or an example `.env`),
/// when it is no placeholder and names no other variable: Sentry's `.env` has
/// `SENTRY_EVENT_RETENTION_DAYS=90`.
pub fn documented_value(k: &str, docs: &[String]) -> Option<String> {
    for d in docs {
        for line in d.lines() {
            let l = line.trim_start_matches(|c: char| c == '#' || c == '-' || c.is_whitespace());
            let l = l.strip_prefix("export ").unwrap_or(l);
            let Some(rest) = l.strip_prefix(k) else {
                continue;
            };
            let Some(v) = rest.strip_prefix('=').or_else(|| rest.strip_prefix(": ")) else {
                continue;
            };
            let v = v
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(['"', '\'', '`']);
            if !v.is_empty() && !v.contains('$') && !v.contains('<') && !placeholder(v) {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Milestone 543 (tentative number): the test value of a variable that a use needs, by its
/// name: a number for a count, a size or a time (`SENTRY_EVENT_RETENTION_DAYS` after
/// `--days`), else [`test_value`].
pub fn test_value_of_use(k: &str) -> String {
    let up = k.to_ascii_uppercase();
    let last = up.rsplit('_').next().unwrap_or("");
    if matches!(
        last,
        "DAYS" | "HOURS" | "MINUTES" | "SECONDS" | "SECS" | "MS" | "TIMEOUT" | "INTERVAL" | "TTL"
    ) {
        return "30".into();
    }
    if matches!(
        last,
        "COUNT"
            | "SIZE"
            | "LIMIT"
            | "MAX"
            | "MIN"
            | "NUM"
            | "NUMBER"
            | "WORKERS"
            | "THREADS"
            | "RETRIES"
            | "CONCURRENCY"
            | "PROCESSES"
            | "REPLICAS"
    ) {
        return "1".into();
    }
    test_value(k)
}

/// Milestone 479 (tentative number): a value that a Compose file or an example `.env` leaves
/// for a person to replace (`REPLACE_WITH_LONG_SECRET`, `replace-me-with-a-64-character-hex-string`,
/// `changeme`, `your-secret`, `<secret>`). Docmost's server refuses its file's `APP_SECRET` at
/// its start.
pub fn placeholder(v: &str) -> bool {
    let low = v.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    const WORDS: &[&str] = &[
        "replace",
        "change",
        "your",
        "generate",
        "random",
        "placeholder",
        "insert",
        "fill",
        "todo",
        "xxx",
        "here",
        "setme",
        "set_me",
        "set-me",
        "putsome",
        "put_",
        "put-",
        "example",
        "something",
        "long_secret",
        "long-secret",
        "strong",
    ];
    WORDS.iter().any(|w| low.contains(w))
        || (low.starts_with('<') && low.ends_with('>'))
        || matches!(
            low.as_str(),
            "secret" | "changeit" | "supersecret" | "mysecret" | "..."
        )
}

/// The form of a generated secret that a text names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretForm {
    /// `n` hexadecimal digits (`openssl rand -hex <n/2>`, "a 64-character hex string").
    Hex(usize),
    /// Base64 of `n` bytes (`openssl rand -base64 <n>`).
    Base64(usize),
    /// Milestone 499 (tentative number): Laravel's application key, which `php artisan
    /// key:generate` makes: `base64:` and base64 of 32 bytes. Laravel refuses another length
    /// (`Unsupported cipher or incorrect key length`).
    Laravel,
    /// Milestone 545 (tentative number): a text that the documentation puts before the
    /// generated part (`echo base64:$(openssl rand -base64 32)`), then the generated part.
    Prefixed(String, Box<SecretForm>),
}

/// Milestone 545 (tentative number): the literal text glued to the front of the command
/// substitution that holds the `rand` command at `at` in `line`: `base64:` of `echo
/// base64:$(openssl rand -base64 32)` or of `APP_KEY=base64:$(...)`. The text stops at a space,
/// `=`, a quote or a bracket.
fn prefix_before(line: &str, at: usize) -> Option<String> {
    let head = &line[..at];
    let open = head.rfind("$(").or_else(|| head.rfind('`'))?;
    // only when the substitution is still open at the `rand` command
    if head[open..].contains(')') || head[open + 1..].contains('`') {
        return None;
    }
    let p: String = head[..open]
        .chars()
        .rev()
        .take_while(|c| !(c.is_whitespace() || "=\"'`([{".contains(*c)))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    (!p.is_empty() && p.len() <= 32).then_some(p)
}

/// The number before or after a word in a text: `rand -hex 32`, `64-character`, `32 characters`.
fn number_near(t: &str, after: &str) -> Option<usize> {
    let i = t.find(after)? + after.len();
    let n: String = t[i..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    n.parse().ok().filter(|n| (8..=512).contains(n))
}

/// The number just before `word` in `t` (`64-character`, `32 characters`).
fn number_before(t: &str, word: &str) -> Option<usize> {
    let i = t.find(word)?;
    let head = t[..i].trim_end_matches([' ', '-']);
    let n: String = head
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    n.parse().ok().filter(|n| (8..=512).contains(n))
}

/// The form that one line names (`openssl rand -hex 32`, `openssl rand -base64 32`, "a
/// 64-character hex string", "at least 32 characters").
pub fn form_in(line: &str) -> Option<SecretForm> {
    let l = line.to_ascii_lowercase();
    if l.contains("key:generate") {
        return Some(SecretForm::Laravel);
    }
    // Milestone 545 (tentative number): a text that the documentation glues before the
    // command (`base64:$(openssl rand -base64 32)`, Laravel's own form) stays in the value
    let keep = |word: &str, f: SecretForm| match prefix_before(line, l.find(word).unwrap_or(0)) {
        Some(p) => SecretForm::Prefixed(p, Box::new(f)),
        None => f,
    };
    if let Some(n) = number_near(&l, "rand -hex") {
        return Some(keep("rand -hex", SecretForm::Hex(2 * n)));
    }
    if let Some(n) = number_near(&l, "rand -base64") {
        return Some(keep("rand -base64", SecretForm::Base64(n)));
    }
    let chars = number_before(&l, "char");
    if let Some(n) = chars {
        return Some(SecretForm::Hex(n));
    }
    if let Some(n) = number_before(&l, "hex") {
        return Some(SecretForm::Hex(n));
    }
    if let Some(n) = number_before(&l, "byte") {
        return Some(if l.contains("hex") {
            SecretForm::Hex(2 * n)
        } else {
            SecretForm::Base64(n)
        });
    }
    None
}

/// The lines of `docs` that tell of the variable `k`: each line that names it, then the comment
/// lines just above it (at most three, nearest first).
fn lines_of<'a>(k: &str, docs: &'a [String]) -> Vec<&'a str> {
    let named = |l: &str| {
        l.match_indices(k).any(|(i, _)| {
            let before = l[..i].chars().last();
            let after = l[i + k.len()..].chars().next();
            !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let mut out = Vec::new();
    for d in docs {
        let lines: Vec<&str> = d.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if !named(l) {
                continue;
            }
            out.push(*l);
            for j in (i.saturating_sub(3)..i).rev() {
                let t = lines[j].trim_start();
                if !(t.starts_with('#') || t.starts_with("//")) {
                    break;
                }
                out.push(t);
            }
        }
    }
    out
}

/// Milestone 479 (tentative number): the form that the documentation names for the variable
/// `k`: a line that names it, or the three lines above it (a Compose file's comment), in each
/// of `docs`.
pub fn secret_form(k: &str, docs: &[String]) -> Option<SecretForm> {
    lines_of(k, docs).into_iter().find_map(form_in)
}

/// Milestone 499 (tentative number): whether the documentation calls the variable `k` required
/// or has a person generate it, on a line that names it or in the comment above it (Snipe-IT's
/// `# REQUIRED. Generate an APP_KEY with ...` over `APP_KEY=`).
pub fn required_by_docs(k: &str, docs: &[String]) -> bool {
    lines_of(k, docs).into_iter().any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("required") || l.contains("generate") || l.contains("must be set")
    })
}

/// Bytes of a secret: SHA-256 of the variable's name, chained, so that every import gives the
/// same value.
fn secret_bytes(k: &str, n: usize) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut out = Vec::new();
    let mut i = 0u32;
    while out.len() < n {
        let mut h = Sha256::new();
        h.update(b"hydo-test-secret\0");
        h.update(k.as_bytes());
        h.update(i.to_be_bytes());
        out.extend_from_slice(&h.finalize());
        i += 1;
    }
    out.truncate(n);
    out
}

/// The test secret of the variable `k` in the form `f`.
pub fn secret_of_form(k: &str, f: SecretForm) -> String {
    match f {
        SecretForm::Laravel => format!("base64:{}", secret_of_form(k, SecretForm::Base64(32))),
        SecretForm::Prefixed(p, f) => format!("{p}{}", secret_of_form(k, *f)),
        SecretForm::Hex(n) => secret_bytes(k, n.div_ceil(2))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()[..n]
            .to_string(),
        SecretForm::Base64(n) => {
            const A: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let b = secret_bytes(k, n);
            let mut s = String::new();
            for c in b.chunks(3) {
                let v = (c[0] as u32) << 16
                    | (*c.get(1).unwrap_or(&0) as u32) << 8
                    | *c.get(2).unwrap_or(&0) as u32;
                for (j, sh) in [18, 12, 6, 0].iter().enumerate() {
                    s.push(if j <= c.len() {
                        A[(v >> sh) as usize & 63] as char
                    } else {
                        '='
                    });
                }
            }
            s
        }
    }
}

/// Milestone 479 (tentative number): the test secret of `k` and how it was made: in the form
/// that the placeholder `value` or the documentation names, else [`test_secret`].
pub fn documented_secret(k: &str, value: Option<&str>, docs: &[String]) -> (String, String) {
    // a placeholder that says hex without a length (Chatwoot's
    // `replace_with_lengthy_secure_hex`): 64 digits, `openssl rand -hex 32`'s
    let hex = value
        .filter(|v| v.to_ascii_lowercase().contains("hex"))
        .map(|_| SecretForm::Hex(64));
    match value
        .and_then(form_in)
        .or_else(|| secret_form(k, docs))
        .or(hex)
    {
        Some(f) => (secret_of_form(k, f.clone()), form_words(&f)),
        None => (test_secret(k), String::new()),
    }
}

/// How the note of an import names the form `f`.
fn form_words(f: &SecretForm) -> String {
    match f {
        SecretForm::Hex(n) => format!(", {n} hexadecimal digits as the documentation asks"),
        SecretForm::Base64(n) => format!(", base64 of {n} bytes as the documentation asks"),
        SecretForm::Laravel => {
            ", Laravel's form (base64: and 32 bytes) as the documentation's key:generate makes"
                .to_string()
        }
        SecretForm::Prefixed(p, f) => format!(
            ", `{p}` and then {}",
            form_words(f).trim_start_matches(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unset_secret_of_the_application_gets_a_test_value() {
        assert!(secret_name("ENCRYPTION_KEY"));
        assert!(secret_name("SECRET_KEY_BASE"));
        assert!(secret_name("TWENTY_APP_SECRET"));
        assert!(!secret_name("FALLBACK_ENCRYPTION_KEY"));
        assert!(!secret_name("STRIPE_SECRET_KEY"));
        assert!(!secret_name("STORAGE_S3_SECRET_ACCESS_KEY"));
        assert!(!secret_name("POSTGRES_PASSWORD"));
        let mut w = Warn::default();
        let mut i = Interp::new(vec![], vec![], false);
        assert_eq!(
            i.sub("${ENCRYPTION_KEY}|${FALLBACK_ENCRYPTION_KEY}", "w", &mut w)
                .unwrap(),
            "hydo-test-secret-encryption-key-0123456789abcdef0123456789abcdef|"
        );
    }

    /// Milestone 535 (tentative number): a `.env` value takes a shell variable only with
    /// `--use-env` (Compose takes the shell's first; hydo's import must not depend on who runs
    /// it), and a value in single quotes or one that Compose refuses stays as written.
    #[test]
    fn a_dot_env_value_takes_the_shell_only_with_use_env() {
        let shell = vec![("FROM_SHELL".to_string(), "s".to_string())];
        let env = vec![("A".to_string(), "a".to_string())];
        let mut w = Warn::default();
        let mut i = Interp::new(env.clone(), shell.clone(), false);
        assert_eq!(
            i.expand_env_value("${A}-${FROM_SHELL}", false, "e", &mut w),
            "a-"
        );
        assert!(
            w.list.iter().any(|(_, t)| t.contains("FROM_SHELL")),
            "{:?}",
            w.list
        );
        let mut i = Interp::new(env, shell, true);
        assert_eq!(
            i.expand_env_value("${A}-${FROM_SHELL}", false, "e", &mut w),
            "a-s"
        );
        assert_eq!(i.expand_env_value("$${A}", true, "e", &mut w), "$${A}");
        assert_eq!(
            i.expand_env_value("$${A}-$A", false, "e", &mut w),
            "$${A}-a"
        );
        assert_eq!(i.expand_env_value("x${", false, "e", &mut w), "x${");
        assert_eq!(i.expand_env_value("${:-x}", false, "e", &mut w), "${:-x}");
        assert!(
            w.list.iter().any(|(_, t)| t.contains("kept as written")),
            "{:?}",
            w.list
        );
    }

    /// Milestone 479 (tentative number): a placeholder of an application's own secret, and a
    /// required one, get a test secret in the form that the documentation names.
    #[test]
    fn a_placeholder_secret_gets_a_documented_test_value() {
        assert!(placeholder("REPLACE_WITH_LONG_SECRET"));
        assert!(placeholder("replace-me-with-a-64-character-hex-string"));
        assert!(placeholder("changeme"));
        assert!(placeholder("<your secret>"));
        assert!(!placeholder("4d5cb825dfaab05b9f"));
        assert!(!placeholder(""));
        assert!(own_secret_name("APP_SECRET"));
        assert!(own_secret_name("TWO_FACTOR_ENCRYPTION_KEY"));
        assert!(own_secret_name("NEXTAUTH_SECRET"));
        assert!(own_secret_name("UTILS_SECRET"));
        assert!(own_secret_name("HYDO_SESSION_TOKEN"));
        assert!(!own_secret_name("STRIPE_SECRET_KEY"));
        assert!(!own_secret_name("OPENAI_API_KEY"));
        assert!(!own_secret_name("POSTGRES_PASSWORD"));
        assert!(!own_secret_name("VAPID_PUBLIC_KEY"));
        assert!(!own_secret_name("SECRET"));
        assert_eq!(
            form_in("# Generate with: openssl rand -hex 32"),
            Some(SecretForm::Hex(64))
        );
        assert_eq!(
            form_in("openssl rand -base64 32"),
            Some(SecretForm::Base64(32))
        );
        assert_eq!(
            form_in("replace-me-with-a-64-character-hex-string"),
            Some(SecretForm::Hex(64))
        );
        assert_eq!(
            form_in("at least 32 characters long"),
            Some(SecretForm::Hex(32))
        );
        assert_eq!(form_in("a random string"), None);
        // Milestone 545 (tentative number): a documented prefix stays in the value
        // (Laravel's `APP_KEY` in a README: `echo base64:$(openssl rand -base64 32)`)
        let laravel = form_in("echo base64:$(openssl rand -base64 32)  # For APP_KEY").unwrap();
        assert_eq!(
            laravel,
            SecretForm::Prefixed("base64:".into(), Box::new(SecretForm::Base64(32)))
        );
        assert_eq!(
            secret_of_form("APP_KEY", laravel.clone()),
            secret_of_form("APP_KEY", SecretForm::Laravel)
        );
        assert_eq!(
            form_in("APP_KEY=\"base64:`openssl rand -base64 32`\""),
            Some(laravel)
        );
        assert_eq!(
            form_in("SECRET=sk_$(openssl rand -hex 16)"),
            Some(SecretForm::Prefixed(
                "sk_".into(),
                Box::new(SecretForm::Hex(32))
            ))
        );
        // no prefix: the command alone, or text that a space or `=` parts from it
        assert_eq!(
            form_in("SECRET=$(openssl rand -hex 16)"),
            Some(SecretForm::Hex(32))
        );
        assert_eq!(
            form_in("echo $(openssl rand -base64 32)  # For JWT_SECRET"),
            Some(SecretForm::Base64(32))
        );
        assert_eq!(
            form_in("run base64: $(openssl rand -base64 32)"),
            Some(SecretForm::Base64(32))
        );
        // a closed substitution before the command is no prefix
        assert_eq!(
            form_in("x$(date) openssl rand -hex 16"),
            Some(SecretForm::Hex(32))
        );
        let readme = "```\necho base64:$(openssl rand -base64 32)  # For APP_KEY\necho $(openssl rand -base64 32)  # For JWT_SECRET\n```\n".to_string();
        let (k, how) = documented_secret("APP_KEY", None, std::slice::from_ref(&readme));
        assert!(k.starts_with("base64:") && k.len() == 51, "{k}");
        assert!(
            how.contains("`base64:` and then base64 of 32 bytes"),
            "{how}"
        );
        let (j, _) = documented_secret("JWT_SECRET", None, std::slice::from_ref(&readme));
        assert_eq!(j.len(), 44, "{j}");
        // Laravel's example `APP_KEY`, exactly 32 characters
        assert!(placeholder("SomeRandomStringOf32CharsExactly"));
        assert_eq!(
            form_in("SomeRandomStringOf32CharsExactly"),
            Some(SecretForm::Hex(32))
        );
        let compose = "services:\n  umami:\n    environment:\n      # Generate with: openssl rand -hex 32\n      APP_SECRET: ${APP_SECRET:?Set APP_SECRET in your .env file}\n".to_string();
        assert_eq!(
            secret_form("APP_SECRET", std::slice::from_ref(&compose)),
            Some(SecretForm::Hex(64))
        );
        assert_eq!(
            secret_form("OTHER_SECRET", std::slice::from_ref(&compose)),
            None
        );
        let hex = secret_of_form("APP_SECRET", SecretForm::Hex(64));
        assert_eq!(hex.len(), 64);
        assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(hex, secret_of_form("APP_SECRET", SecretForm::Hex(64)));
        assert_ne!(hex, secret_of_form("JWT_SECRET", SecretForm::Hex(64)));
        assert_eq!(secret_of_form("K", SecretForm::Base64(32)).len(), 44);
        assert!(secret_of_form("K", SecretForm::Base64(32)).ends_with('='));
        // the required variable of Umami's Compose file, with no .env
        let mut w = Warn::default();
        let mut i = Interp::new(vec![], vec![], false);
        i.docs = vec![compose];
        let got = i
            .sub(
                "${APP_SECRET:?Set APP_SECRET in your .env file}",
                "w",
                &mut w,
            )
            .unwrap();
        assert_eq!(got, hex);
        // Milestone 499 (tentative number): a required variable that is no secret gets a test
        // value by its name, and a database URL the URL of the Compose file's database
        assert_eq!(i.sub("${DB_HOST:?need}", "w", &mut w).unwrap(), "localhost");
        i.database = Some(DbHint {
            scheme: "postgresql",
            service: "database".into(),
            port: 5432,
            user: "${POSTGRES_USER:?err}".into(),
            password: "${POSTGRES_PASSWORD:?err}".into(),
            db: "${POSTGRES_DB:?err}".into(),
        });
        assert_eq!(
            i.sub("${APP_DATABASE_URL:?err}|${DIRECT_URL:-${APP_DATABASE_URL}}|${POSTGRES_USER:?err}", "w", &mut w)
                .unwrap(),
            "postgresql://hydo:hydo-test-password@database:5432/hydo|postgresql://hydo:hydo-test-password@database:5432/hydo|hydo"
        );
    }

    /// Milestone 543 (tentative number): a variable that nothing sets, whose empty value the
    /// Compose file shows to break a service, gets one test value in every use: DocuSeal's
    /// `--from $HOST` (a host name, also in the service above), Formbricks' password of SpiceDB's
    /// database that its bootstrap checks (also inside two URLs with `:-`), a URL's host, and a
    /// required one used plainly above its `:?`. A variable without such a use stays empty, as
    /// in Compose, and a default that is not empty is kept.
    #[test]
    fn a_needed_variable_gets_one_value_in_every_use() {
        let doc = crate::yaml::safe_load(
            r#"
services:
  app:
    environment:
      - FORCE_SSL=${HOST}
      - PLAIN=${NOTHING}
      - KEEP=${PORT_X:-8080}
      - EARLY=${PW_REQ}
  caddy:
    command: caddy reverse-proxy --from $HOST --to app:3000
  boot:
    entrypoint:
      - /bin/sh
      - -ec
      - |
        if [ -z "$$DB_PASSWORD" ]; then
          echo "DB_PASSWORD is required" >&2
          exit 1
        fi
    environment:
      DB_PASSWORD: ${AUTH_DB_PASSWORD:-}
  spice:
    environment:
      URI: ${CONN:-postgresql://spice:${AUTH_DB_PASSWORD:-}@postgres:5432/spice}
      API: http://${API_HOST}:8080/v1
      LATE: ${PW_REQ:?set it}
"#,
        )
        .unwrap();
        let mut i = Interp::new(vec![("NOTHING".into(), String::new())], vec![], false);
        i.plan_needs(&doc);
        let names: Vec<&str> = i.needs.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            ["API_HOST", "PW_REQ", "HOST", "AUTH_DB_PASSWORD"],
            "{:?}",
            i.needs
        );
        assert!(i.needs[0].host && !i.needs[1].host && i.needs[2].host && !i.needs[3].host);
        let mut w = Warn::default();
        let out = i.walk(&doc, "compose", &mut w).unwrap();
        let text = format!("{out:?}");
        for want in [
            "FORCE_SSL=localhost",
            "PLAIN=\"",
            "KEEP=8080",
            "EARLY=hydo",
            "--from localhost --to",
            "hydo-test-password",
            "postgresql://spice:hydo-test-password@postgres:5432/spice",
            "http://localhost:8080/v1",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
        assert!(
            text.contains(r#"Str("hydo")"#),
            "LATE keeps EARLY's value: {text}"
        );
        let made: Vec<&str> = i.made.iter().map(|(k, _, _)| k.as_str()).collect();
        assert_eq!(
            made,
            ["HOST", "PW_REQ", "AUTH_DB_PASSWORD", "API_HOST"],
            "{:?}",
            i.made
        );
        assert!(
            w.list
                .iter()
                .any(|(_, t)| t.contains("passes it to --from")),
            "{:?}",
            w.list
        );
        // a variable that a .env sets is no need, and nothing without such a use is one
        let mut j = Interp::new(vec![("HOST".into(), "x.example".into())], vec![], false);
        j.plan_needs(&doc);
        assert!(!j.needs.iter().any(|n| n.name == "HOST"), "{:?}", j.needs);
        assert!(!j
            .needs
            .iter()
            .any(|n| n.name == "NOTHING" || n.name == "PORT_X"));
    }

    #[test]
    fn interpolates() {
        let mut w = Warn::default();
        let mut i = Interp::new(
            vec![("A".into(), "1".into()), ("E".into(), String::new())],
            vec![],
            false,
        );
        let mut s = |x: &str| i.sub(x, "w", &mut w);
        assert_eq!(
            s("$A-${A}-$$-${B:-d$A}-${E:-x}-${E-x}-${A:+r}-${B+r}").unwrap(),
            "1-1-$$-d1-x--r-"
        );
        assert_eq!(s("${A").unwrap(), "${A");
        assert_eq!(s("$ 1").unwrap(), "$ 1");
        assert_eq!(s("${B:?need}").unwrap(), "hydo");
        assert!(s("${1x}").is_err());
    }
}
