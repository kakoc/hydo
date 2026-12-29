#![doc = include_str!("../README.md")]
//!
//! ## Notes for hydo's developers
//!
//! `hydo compose` / `hydo-compose`: turn a docker-compose.yaml into a starting hydo.yaml
//! (MANIFEST.md, "From Docker Compose"). The Rust port of hydo/onboard/hydo_compose.py, which it
//! replaces: for the same Compose file, options and lock file it writes the same hydo.yaml,
//! fetch-images.sh and hydo-compose.lock.json and prints the same messages (docs/HISTORY.md, M106).
//!
//! Differences from the Python, on purpose:
//! - The Compose file is read with PyYAML's `safe_load` semantics (src/yaml.rs), which the Python
//!   used when PyYAML was installed; without PyYAML it used hydo-build's YAML subset instead.
//! - Images are resolved to digests by talking to the registry directly (src/registry.rs, the
//!   requests `skopeo inspect --raw` and `skopeo inspect --config --raw` make), so no skopeo is
//!   needed. `hydo-fetch-image` (the port of fetch_image.py) copies an image by digest.
//! - Where the Python stopped with a traceback (input it did not expect, such as a service that
//!   is not a mapping), this prints one `hydo-compose: <reason>` line (the exit status is 1 in
//!   both).

pub mod creds;
pub mod interp;
pub mod k8s;
pub mod localbuild;
pub mod ocilocal;
pub mod openapi;
pub mod ports;
pub mod pyval;
pub mod registry;
pub mod reimport;
pub mod shlex;
pub mod start;
pub mod yaml;

use hydo_image::own_name_line_all;
use interp::{parse_env_file, read_text, Interp};
use pyval::{as_list, dumps_str, pstr, repr, Y};
use regex::Regex;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const USAGE: &str = include_str!("usage.txt");

/// The lock file's `generated_by` (Milestone 239; before, the path of the deleted Python
/// importer, `hvx/onboard/hydo-compose`). The lock file stays outside the image: hydo-build
/// copies only the folder's `workload/` and `checks/` (and `regressions/` before the fingerprint
/// epoch 4, Milestone 269).
pub const GENERATED_BY: &str = "hydo compose";

const ADDR_BASE: usize = 11; // 127.0.0.11, .12, ... ; 10.89.0.11, .12, ... (network: bridge)
const BRIDGE_GW: &str = "10.89.0.1"; // hydo-build's NET_GW: the bridge's own address
const DEFAULT_SVC_RAM: i128 = 256;

/// Known image families: (match on the repository's last path component, ram MiB, data MiB, cpu).
const FAMILIES: &[(&str, i128, i128, Option<&str>)] = &[
    // Milestone 437 (tentative number): pgvector's image is PostgreSQL's with the extension
    (r"^(postgres|postgis|timescaledb|pgvector)", 384, 1024, None),
    (r"^(mysql|mariadb|percona)", 640, 1024, None),
    (r"^(redis|valkey|keydb)", 96, 256, None),
    (r"^(mongo)", 640, 1024, None),
    (
        r"^(kafka|cp-kafka|zookeeper|cp-zookeeper|elasticsearch|opensearch|cassandra|keycloak)",
        1024,
        1024,
        None,
    ),
    (r"^(rabbitmq)", 384, 512, None),
    (r"^(memcached|nginx|haproxy|traefik|caddy)", 64, 128, None),
    // Milestone 427: Mattermost's server is about 440 MiB resident, and its prepackaged plugins
    // run as processes of their own; with the default 256 MiB it exited during their start
    (r"^mattermost", 1536, 512, None),
    (r"^restate$", 512, 1024, Some("v3")), // restatedev/restate: built with target-cpu=broadwell (M68)
    // Milestone 556 (tentative number): KurrentDB (EventStoreDB) allocates each chunk file whole,
    // 256 MiB, and a node that recovers or truncates writes a new chunk beside the last one; a
    // .NET node is about 600 MiB resident. Three nodes with 128 MiB each of a data disk of
    // 768 MiB stopped with `because the disk was full` (bug campaign Z)
    (r"^(eventstore|kurrentdb)$", 768, 768, None),
];

/// Milestone 437 (tentative number): settings that a known image needs at its first start,
/// which its guide gives and a Compose file may lack: (the repository's last part, the key, the
/// value, why). Each is added only when the service's environment lacks the key.
const FIRST_START: &[(&str, &str, &str, &str)] = &[(
    "uptime-kuma",
    "UPTIME_KUMA_DB_TYPE",
    "sqlite",
    "Uptime Kuma 2 serves only a page that asks a person to choose its database until this is set",
)];

/// Milestone 437 (tentative number): a known image's one-time command before its first start,
/// which its guide has a person run and the Compose file does not: (the repository's last part,
/// the words that the service's command has, the command, why). It runs in the service's
/// `setup:` once for the data disk (`/data/.hydo/first.<service>.done`), as a person runs it
/// once.
const FIRST_COMMAND: &[(&str, &[&str], &str, &str)] = &[(
    "chatwoot",
    &["rails", "s"],
    "bundle exec rails db:chatwoot_prepare",
    "Chatwoot's guide runs it once before the first start: it makes the database and loads its schema, without which Rails stops (\"We could not find your database\")",
)];

const HANDLED: &[&str] = &[
    "image",
    "command",
    "entrypoint",
    "environment",
    "env_file",
    "working_dir",
    "user",
    "depends_on",
    "healthcheck",
    "ports",
    "expose",
    "volumes",
    "restart",
    "container_name",
    "hostname",
    "networks",
    "extra_hosts",
    "links",
    "tmpfs",
    "profiles",
    "build",
    "deploy",
    "mem_limit",
    "mem_reservation",
    "secrets",
    "platform",
    "ulimits",
    "sysctls",
    "shm_size",
];
const IGNORED: &[&str] = &[
    "labels",
    "logging",
    "stdin_open",
    "tty",
    "stop_signal",
    "stop_grace_period",
    "domainname",
    "pull_policy",
    "annotations",
    "attach",
    "cpu_count",
    "cpu_percent",
    "cpu_shares",
    "cpus",
    "cpu_quota",
    "cpu_period",
    "cpuset",
    "oom_score_adj",
    "oom_kill_disable",
    "x-*",
];
const UNSUPPORTED: &[(&str, &str)] = &[
    ("privileged", "hydo runs every service as a plain process (no capabilities beyond root's); remove it if the program does not need it"),
    ("cap_add", "capabilities are not modelled; programs run as root or as their user"),
    ("cap_drop", "capabilities are not modelled"),
    ("devices", "host devices are not available in the guest; drop the service or replace the device"),
    ("device_cgroup_rules", "host devices are not available in the guest"),
    ("security_opt", "seccomp/AppArmor profiles are not applied"),
    ("network_mode", "every service has its own network namespace on one bridge (or, with --network loopback, all share one loopback network); network_mode is ignored"),
    ("pid", "pid namespaces are not modelled; services see each other's processes"),
    ("ipc", "ipc namespaces are not modelled"),
    ("uts", "with network: bridge each service has its own host name (its hostname:, else its name; guest.service_hostnames); uts: is ignored"),
    ("userns_mode", "user namespaces are not modelled"),
    ("cgroup", "cgroups are not modelled"),
    ("cgroup_parent", "cgroups are not modelled"),
    ("dns", "there is no DNS in the guest; names resolve through /etc/hosts"),
    ("dns_search", "there is no DNS in the guest"),
    ("dns_opt", "there is no DNS in the guest"),
    ("init", "there is no init process per service (no tini); a program that must reap children should be started by its own init"),
    ("volumes_from", "list the volumes explicitly in each service"),
    ("extends", "inline the extended service (or run `docker compose config` and import its output)"),
    ("configs", "use a bind mount of the file instead"),
    ("scale", "one instance per service; copy the service to get more"),
    ("isolation", "not modelled"),
    ("group_add", "add the groups in the image's /etc/group"),
    ("runtime", "not modelled"),
    ("storage_opt", "not modelled"),
    ("mac_address", "not modelled"),
    ("post_start", "add the commands to the service's setup: or to provision:"),
    ("pre_stop", "not modelled"),
    ("develop", "not modelled"),
    ("gpus", "no GPUs in the guest"),
];
const SPECIAL_HOST: &[&str] = &[
    "/var/run/docker.sock",
    "/run/docker.sock",
    "/etc/localtime",
    "/etc/timezone",
    "/proc",
    "/sys",
    "/dev",
    "/var/lib/docker",
    "/lib/modules",
];

// ---------------------------------------------------------------- errors and warnings

/// A refusal: `hydo-compose: <message>`, exit status 1.
#[derive(Debug, Clone)]
pub struct ComposeError(pub String);

impl fmt::Display for ComposeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl ComposeError {
    /// Python's OSError text: `[Errno 2] No such file or directory: '/x'`.
    pub fn os(e: std::io::Error, p: &str) -> ComposeError {
        let n = e.raw_os_error().unwrap_or(0);
        let msg = e.to_string();
        let msg = msg.split(" (os error").next().unwrap_or(&msg).to_string();
        ComposeError(format!(
            "[Errno {n}] {msg}: {}",
            hydo_manifest::py::repr_str(p)
        ))
    }
}

type R<T> = Result<T, ComposeError>;

fn err<T>(m: impl Into<String>) -> R<T> {
    Err(ComposeError(m.into()))
}

/// The warnings, in order, each once.
#[derive(Default, Debug)]
pub struct Warn {
    pub list: Vec<(String, String)>,
}

impl Warn {
    pub fn warn(&mut self, key: &str, text: String) {
        if !self.list.iter().any(|(k, t)| k == key && *t == text) {
            self.list.push((key.to_string(), text));
        }
    }
}

/// A Compose `user:` that a person must fill in, not a user (Milestone 421): empty, a side of
/// `user:group` left empty (an unset `${UID}`), or a side in capitals that names a user or a
/// group id (`UID`, `GID`, `PUID`, `MY_UID`, `USER`, `GROUP`). Docker runs no service with it.
pub fn user_placeholder(u: &str) -> bool {
    let u = u.trim();
    if u.is_empty() {
        return true;
    }
    let place = |p: &str| {
        p.is_empty()
            || p.contains('$')
            || (p.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                && ["UID", "GID", "USER", "GROUP"]
                    .iter()
                    .any(|w| p.contains(w)))
    };
    match u.split_once(':') {
        Some((a, b)) => place(a) || place(b),
        None => place(u),
    }
}

/// Whether the service starts s6-overlay (Milestone 443, tentative number): its entrypoint (the
/// Compose file's, else the image's) is `/init`, or the image's own entrypoint runs and its `Env`
/// sets an `S6_` variable, as every image of linuxserver.io does. s6-overlay's `/init` stops
/// with `can only run as pid 1` unless it is process 1, which a container's program is.
fn starts_s6_overlay(cfg: &Y, ent: Option<&[String]>) -> bool {
    let image_ent: Vec<String> = as_list(Some(cfg.getn("Entrypoint")))
        .iter()
        .map(pstr)
        .collect();
    let first = match ent {
        Some(e) => e.first().cloned(),
        None => image_ent.first().cloned(),
    };
    if first.as_deref() == Some("/init") {
        return true;
    }
    let own = ent.is_none() && !image_ent.is_empty();
    own && as_list(Some(cfg.getn("Env")))
        .iter()
        .any(|e| pstr(e).starts_with("S6_"))
}

/// Milestone 558 (tentative number): the command of a service's start, as Docker runs it (the
/// Compose file's `entrypoint:`, else the image's `Entrypoint`, then the Compose file's
/// `command:`, else the image's `Cmd` unless the Compose file set the entrypoint), that starts a
/// daemon through systemctl ([`hydo_manifest::oci::systemctl_start`]): `sh -c "service apache2
/// start && tail -f /dev/null"`. An entrypoint script that does so is read from the image's
/// layers by `hydo build --check`, which this import does not have.
fn systemctl_start_of(cfg: &Y, ent: Option<&[String]>, cmd: Option<&[String]>) -> Option<String> {
    let image = |k: &str| -> Vec<String> { as_list(Some(cfg.getn(k))).iter().map(pstr).collect() };
    let mut argv: Vec<String> = match ent {
        Some(e) => e.to_vec(),
        None => image("Entrypoint"),
    };
    match cmd {
        Some(c) => argv.extend(c.iter().cloned()),
        None if ent.is_none() => argv.extend(image("Cmd")),
        None => {}
    }
    hydo_manifest::oci::systemctl_start(&argv.join(" ")).map(|(_, c)| c)
}

/// Milestone 435: the version of a MongoDB server image that needs AVX (5.0 and later), by the
/// repository's last part and the tag; None for an older one or another image. A tag without a
/// version (`latest`, a digest only) is a new MongoDB.
fn mongo_avx(base: &str, tag: Option<&str>) -> Option<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| re(r"^mongo(db)?(-community-server|-enterprise-server)?$"));
    if !r.is_match(base) {
        return None;
    }
    let tag = tag.filter(|t| !t.is_empty()).unwrap_or("latest");
    let digits: String = tag.chars().take_while(|c| c.is_ascii_digit()).collect();
    match digits.parse::<u32>() {
        Ok(major) if major >= 5 => Some(tag.to_string()),
        Ok(_) => None,
        Err(_) => Some(tag.to_string()),
    }
}

// ---------------------------------------------------------------- restart policies (M134)

/// A Compose `restart:` value in Compose's words, or None when it is not one.
fn compose_restart(v: &Y) -> Option<String> {
    let s = match v {
        Y::Bool(false) => return Some("no".into()),
        _ => pstr(v),
    };
    match s.as_str() {
        "no" | "False" | "false" => Some("no".into()),
        "always" | "unless-stopped" | "on-failure" => Some(s),
        _ => s
            .strip_prefix("on-failure:")
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|n| n.parse::<u64>().ok())
            .map(|n| format!("on-failure:{n}")),
    }
}

// ---------------------------------------------------------------- small Python helpers

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap()
}

/// `re.match(pattern + "$")`: a full match, or one that leaves a single final newline.
fn match_dollar(r: &Regex, s: &str) -> bool {
    r.is_match(s) || (s.ends_with('\n') && r.is_match(&s[..s.len() - 1]))
}

fn plain_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^[A-Za-z0-9_./][A-Za-z0-9_./@+=-]*$"))
}

fn path_ok_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^/[A-Za-z0-9._@+=,:/-]*$"))
}

/// The named volume (`safe_name` of its source) a Compose `volumes:` entry puts on `/data`, if it
/// is one: the short form `name:/data[:opts]` or the long form `{type: volume, source, target}`.
fn named_volume_on_data(v: &Y) -> Option<String> {
    named_volume(v)
        .filter(|(_, tgt)| tgt == "/data")
        .map(|(name, _)| name)
}

/// A named volume entry (`name:/target`, or `type: volume` with a source): its safe name and its
/// normalised target.
fn named_volume(v: &Y) -> Option<(String, String)> {
    let (typ, src, tgt) = if v.is_map() {
        (
            pstr(v.get("type").unwrap_or(&Y::s("volume"))),
            v.getn("source").clone(),
            v.getn("target").clone(),
        )
    } else {
        let vs = pstr(v);
        let parts: Vec<&str> = vs.split(':').collect();
        if parts.len() < 2 || parts[0].starts_with(['.', '/', '~']) {
            return None;
        }
        ("volume".to_string(), Y::s(parts[0]), Y::s(parts[1]))
    };
    let Y::Str(s) = src else { return None };
    (typ == "volume" && !s.is_empty())
        .then(|| (safe_name(&s), hydo_manifest::py::normpath(&pstr(&tgt))))
}

/// `re.sub(r"[^A-Za-z0-9._-]", "_", s)`.
/// Whether a Compose service keeps data (Milestone 363): a named or anonymous volume among its
/// `volumes:`, or a `VOLUME` of its image. A bind mount of the host's file or folder and a tmpfs
/// keep none.
fn keeps_data(s: &Y, cfg: &Y) -> bool {
    let volume = |v: &Y| {
        if v.is_map() {
            return pstr(v.get("type").unwrap_or(&Y::s("volume"))) == "volume";
        }
        let vs = pstr(v);
        match vs.split_once(':') {
            None => true,
            Some((src, _)) => !src.starts_with(['.', '/', '~']),
        }
    };
    as_list(s.get("volumes")).iter().any(volume) || !cfg.getn("Volumes").iter_keys().is_empty()
}

fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `os.path.isabs`.
fn isabs(p: &str) -> bool {
    p.starts_with('/')
}

/// `os.path.join(a, b)`.
fn join(a: &str, b: &str) -> String {
    if isabs(b) || a.is_empty() {
        b.to_string()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

/// `os.path.relpath(path, start)`.
/// `file` in the output's folder, as the header's commands name it: relative to the folder the
/// import ran in when `--out` was relative (`hydo/hydo.yaml` from a repository's root gives
/// `hydo build hydo/hydo.yaml`), else the bare name, so that no absolute path of the machine goes
/// into the file. Before 0.3.1 the header always named the bare file, which is wrong from the
/// repository's root.
fn in_out_dir(out: &str, file: &str) -> String {
    let dir = hydo_manifest::py::dirname(out);
    if out.starts_with('/') || dir.is_empty() || dir == "." || dir.split('/').any(|c| c == "..") {
        file.to_string()
    } else {
        format!("{dir}/{file}")
    }
}

/// Milestone 479 (tentative number): whether a Compose file's text uses a variable (`$VAR`,
/// `${VAR}`; `$$` is a literal dollar sign).
fn uses_variables(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            match b.get(i + 1) {
                Some(b'$') => {
                    i += 2;
                    continue;
                }
                Some(c) if *c == b'{' || c.is_ascii_alphabetic() || *c == b'_' => return true,
                _ => {}
            }
        }
        i += 1;
    }
    false
}

/// Milestone 479 (tentative number): the texts that may say how the project's secrets are made:
/// the Compose file (its comments), the README files and the example `.env` files beside it.
fn secret_docs(dir: &str, compose: &str) -> Vec<String> {
    let mut docs = vec![compose.to_string()];
    for n in [
        "README.md",
        "readme.md",
        "README",
        "README.rst",
        ".env.example",
        ".env.sample",
        ".env.dist",
        ".env.template",
        ".env.docker",
        ".env-sample",
        ".env-example",
        "example.env",
    ] {
        if let Ok(t) = std::fs::read_to_string(join(dir, n)) {
            docs.push(t);
        }
    }
    docs
}

/// Milestone 499 (tentative number): the Compose file's first PostgreSQL or MySQL service, as
/// its text writes it (before interpolation), for a required database URL that no `.env` sets.
fn database_hint(doc: &Y) -> Option<interp::DbHint> {
    for (n, s) in doc.getn("services").map_items() {
        let image = pstr(s.getn("image"));
        let repo = image.split(['@', ':']).next().unwrap_or("");
        let short = repo.rsplit('/').next().unwrap_or("");
        let (scheme, port, keys, defaults) = if re(FAMILIES[0].0).is_match(short) {
            (
                "postgresql",
                5432,
                ["POSTGRES_USER", "POSTGRES_PASSWORD", "POSTGRES_DB"],
                ["postgres", "", ""],
            )
        } else if re(FAMILIES[1].0).is_match(short) {
            (
                "mysql",
                3306,
                ["MYSQL_USER", "MYSQL_PASSWORD", "MYSQL_DATABASE"],
                ["root", "", ""],
            )
        } else {
            continue;
        };
        let env = s.getn("environment");
        let get = |k: &str| -> Option<String> {
            match env {
                Y::Map(m) => m.iter().find(|(x, _)| pstr(x) == k).map(|(_, v)| pstr(v)),
                Y::Seq(a) => a.iter().find_map(|e| {
                    let e = pstr(e);
                    e.split_once('=')
                        .filter(|(x, _)| *x == k)
                        .map(|(_, v)| v.to_string())
                }),
                _ => None,
            }
        };
        let [u, p, d] = keys.map(get);
        return Some(interp::DbHint {
            scheme,
            service: pstr(n),
            port,
            user: u.unwrap_or_else(|| defaults[0].into()),
            password: p.unwrap_or_else(|| defaults[1].into()),
            db: d.unwrap_or_else(|| defaults[2].into()),
        });
    }
    None
}

/// Milestone 437 (tentative number): the example of a missing environment file that a project
/// keeps beside it (`.env.example`, `.env.sample`, `.env.dist`, `.env.template`, and Immich's
/// `example.env` for `.env`). Milestone 499 (tentative number): first `.env.docker`, the file
/// that a guide for Docker copies to `.env` (Snipe-IT's `cp .env.docker .env`; its
/// `.env.example` is for a server without Docker).
fn example_beside(p: &str) -> Option<String> {
    let mut c: Vec<String> = ["docker", "example", "sample", "dist", "template"]
        .iter()
        .map(|x| format!("{p}.{x}"))
        .collect();
    // Milestone 499 (tentative number): Joplin Server's `.env-sample`
    c.extend(["sample", "example"].iter().map(|x| format!("{p}-{x}")));
    let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
    if name.starts_with('.') {
        c.push(if dir.is_empty() {
            format!("example{name}")
        } else {
            format!("{dir}/example{name}")
        });
        // Milestone 505 (tentative number): Kutt's `.example.env`
        c.push(if dir.is_empty() {
            format!(".example{name}")
        } else {
            format!("{dir}/.example{name}")
        });
    }
    c.into_iter().find(|c| Path::new(c).is_file())
}

/// Milestone 505 (tentative number): the variables that a guide has a person write into the env
/// file `name` one line at a time (`echo "KEY=..." > .env`, `echo "KEY=..." >> .env`,
/// `printf ...`), in the order of the texts `docs`, each with a test value: an application's own
/// secret in the form that the line names ([`interp::documented_secret`]), any other variable
/// [`interp::test_value`] (a password `hydo-test-password`). Zipline 4.8.5's README writes
/// `POSTGRESQL_PASSWORD` and `CORE_SECRET` so, and keeps no example `.env`.
fn env_from_docs(name: &str, docs: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for d in docs {
        for l in d.lines() {
            let t = l.trim_start().trim_start_matches(['$', ' ']);
            let Some(rest) = t
                .strip_prefix("echo ")
                .or_else(|| t.strip_prefix("printf "))
            else {
                continue;
            };
            let Some(gt) = rest.rfind('>') else { continue };
            let target = rest[gt + 1..].trim();
            if target.split_whitespace().next() != Some(name) {
                continue;
            }
            let body = rest.trim_start().trim_start_matches(['"', '\'']);
            let Some((k, _)) = body.split_once('=') else {
                continue;
            };
            if k.is_empty()
                || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || !k.as_bytes()[0].is_ascii_alphabetic()
                || out.iter().any(|(x, _)| x == k)
            {
                continue;
            }
            let v = if interp::own_secret_name(k) {
                interp::documented_secret(k, None, docs).0
            } else {
                interp::test_value(k)
            };
            out.push((k.to_string(), v));
        }
    }
    out
}

/// Milestone 505 (tentative number): the example of a missing env file `p` whose name goes on
/// with the words of the Compose file's name: `.env.docker.production` for
/// `docker-compose.production.yml` (LinkAce 2.6.5 keeps `.env.docker.production`,
/// `.env.local.production` and `.env.sqlite.production` beside it, and its guide copies the
/// first to `.env`). Each candidate `<name>.<words>` counts the words that the Compose file's
/// name has; a word of another setup that the Compose file's name lacks (`dev`, `local`,
/// `test`, `sqlite`, ...) counts against it. The best one with at least one word in common, the
/// fewest other words, then the name.
fn example_by_compose(p: &str, compose: &str) -> Option<String> {
    let (dir, name) = p.rsplit_once('/').unwrap_or((".", p));
    let cname = compose
        .rsplit('/')
        .next()
        .unwrap_or(compose)
        .to_ascii_lowercase();
    let cname = cname
        .strip_suffix(".yml")
        .or_else(|| cname.strip_suffix(".yaml"))
        .unwrap_or(&cname)
        .to_string();
    let cwords: Vec<&str> = cname
        .split(['.', '-', '_'])
        .filter(|w| !w.is_empty())
        .collect();
    const OTHER_SETUP: &[&str] = &[
        "dev",
        "development",
        "local",
        "test",
        "testing",
        "ci",
        "e2e",
    ];
    let mut best: Option<(i64, i64, String)> = None;
    for e in std::fs::read_dir(if dir.is_empty() { "." } else { dir })
        .ok()?
        .flatten()
    {
        let n = e.file_name().to_string_lossy().to_string();
        let Some(rest) = n.strip_prefix(&format!("{name}.")) else {
            continue;
        };
        if !e.path().is_file() {
            continue;
        }
        let words: Vec<String> = rest
            .to_ascii_lowercase()
            .split(['.', '-', '_'])
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        if words
            .iter()
            .any(|w| OTHER_SETUP.contains(&w.as_str()) && !cwords.contains(&w.as_str()))
        {
            continue;
        }
        let common = words
            .iter()
            .filter(|w| cwords.contains(&w.as_str()))
            .count() as i64;
        if common == 0 {
            continue;
        }
        let other = words.len() as i64 - common;
        let key = (common, -other, n.clone());
        let better = match &best {
            None => true,
            Some((c, o, b)) => {
                (common, -other) > (*c, *o) || ((common, -other) == (*c, *o) && n < *b)
            }
        };
        if better {
            best = Some(key);
        }
    }
    best.map(|(_, _, n)| {
        if dir.is_empty() {
            n
        } else {
            format!("{dir}/{n}")
        }
    })
}

/// Milestone 503 (tentative number): the example of a service's missing env file that is not
/// beside it: an example of the same file name in the Compose file's folder `cdir`, then in the
/// folders above it up to the repository's top (the first that holds `.git`, at most four
/// levels up). A service of a monorepo reads `apps/web/.env`, and the guide may keep the example
/// at the top.
fn example_elsewhere(p: &str, cdir: &str) -> Option<String> {
    let name = p.rsplit('/').next().unwrap_or(p);
    if !name.starts_with(".env") && !name.ends_with(".env") {
        return None;
    }
    let mut dir = PathBuf::from(cdir);
    for _ in 0..5 {
        let here = dir.join(name);
        if here.to_string_lossy() != p {
            if let Some(ex) = example_beside(&here.to_string_lossy()) {
                return Some(ex);
            }
        }
        if dir.join(".git").exists() || !dir.pop() {
            break;
        }
    }
    None
}

/// Milestone 503 (tentative number): the variables of a first administrator that a service's
/// block of a Compose file's text leaves in comments (`# - DEFAULT_ADMIN_PASSWORD=demo`, or `#
/// ADMIN_PASSWORD: demo`), with hydo's test account as their values: a password variable whose
/// prefix names an administrator or a first user (`ADMIN`, `SUPERUSER`, `OWNER`, `INITIAL`,
/// `FIRST`, `DEFAULT_USER`) and no other system's account (a database's, a mail server's), and the
/// variables of the same prefix that name the user (`_EMAIL`, `_USERNAME`, `_USER`, `_NAME`,
/// `_LOGIN`). A variable that names a file (`_FILE`) is left out. The user's name is `hydodrive`,
/// letters only: some apps refuse a dash in a user name (Planka).
pub fn commented_account(text: &str, service: &str) -> Vec<(String, String)> {
    const ACCOUNT: &[&str] = &[
        "ADMIN",
        "ADMINISTRATOR",
        "SUPERUSER",
        "DEFAULTUSER",
        "OWNER",
        "INITIAL",
        "FIRST",
        "SUPERADMIN",
        "ROOTUSER",
    ];
    const OTHER: &[&str] = &[
        "DB", "DATABASE", "POSTGRES", "PG", "MYSQL", "MARIADB", "MONGO", "REDIS", "SMTP", "MAIL",
        "S3", "MINIO", "RABBITMQ", "LDAP", "SSL", "TLS", "PROXY", "ELASTIC", "MEILI", "OIDC",
        "OAUTH", "SAML",
    ];
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let Some(top) = lines.iter().position(|l| l.trim_end() == "services:") else {
        return Vec::new();
    };
    let Some(si) = lines[top + 1..]
        .iter()
        .find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| indent(l))
        .filter(|i| *i > 0)
    else {
        return Vec::new();
    };
    let Some(start) = lines[top + 1..].iter().position(|l| {
        indent(l) == si
            && !l.trim_start().starts_with('#')
            && l.trim().trim_end_matches(':').trim_matches(['"', '\'']) == service
    }) else {
        return Vec::new();
    };
    let start = top + 1 + start;
    let entry = regex::Regex::new(
        r#"^#+\s*(?:-\s*)?["']?([A-Z][A-Z0-9_]*[A-Z0-9])\s*(?:=|:\s)\s*["']?([^"'#]*)"#,
    )
    .expect("a valid pattern");
    let mut found: Vec<String> = Vec::new();
    for l in &lines[start + 1..] {
        let t = l.trim();
        if !t.is_empty() && !t.starts_with('#') && indent(l) <= si {
            break;
        }
        if let Some(c) = entry.captures(t) {
            found.push(c[1].to_string());
        }
    }
    const PASS: &[&str] = &["_PASSWORD", "_PASSWD", "_PASS", "_PWD"];
    const USER: &[&str] = &[
        "_EMAIL",
        "_MAIL",
        "_USERNAME",
        "_USER_NAME",
        "_USER",
        "_NAME",
        "_LOGIN",
    ];
    let mut out = Vec::new();
    for k in &found {
        let Some(pre) = PASS.iter().find_map(|x| k.strip_suffix(x)) else {
            continue;
        };
        let words: Vec<&str> = pre.split('_').collect();
        if pre.is_empty()
            || words.iter().any(|w| OTHER.contains(w))
            || !words.iter().any(|w| ACCOUNT.contains(w))
        {
            continue;
        }
        out.push((k.clone(), "Hydo-drive-pass-1".to_string()));
        for u in USER {
            let uk = format!("{pre}{u}");
            if found.contains(&uk) && !out.iter().any(|(x, _)| *x == uk) {
                // a user name of letters only (Planka refuses
                // a dash)
                let v = if u.contains("MAIL") {
                    "hydo-drive@example.com"
                } else {
                    "hydodrive"
                };
                out.push((uk, v.to_string()));
            }
        }
        break;
    }
    out
}

/// Milestone 437 (tentative number): the services of a Compose file's text that carry a YAML
/// anchor (`base: &base`), with the services that merge it (`<<: *base`); only anchors that
/// some other service merges.
fn anchor_services(text: &str) -> Vec<(String, Vec<String>)> {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let Some(top) = lines.iter().position(|l| l.trim_end() == "services:") else {
        return Vec::new();
    };
    // the services' indentation: that of the first key under `services:`
    let Some(si) = lines[top + 1..]
        .iter()
        .find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| indent(l))
        .filter(|i| *i > 0)
    else {
        return Vec::new();
    };
    let mut svcs: Vec<(String, Option<String>, Vec<String>)> = Vec::new();
    for l in &lines[top + 1..] {
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        let i = indent(l);
        if i == 0 {
            break;
        }
        let t = l.trim();
        if i == si {
            let Some((name, rest)) = t.split_once(':') else {
                continue;
            };
            let rest = rest.split('#').next().unwrap_or("").trim();
            let anchor = rest
                .strip_prefix('&')
                .map(|a| a.split_whitespace().next().unwrap_or("").to_string());
            svcs.push((
                name.trim().trim_matches(['"', '\'']).to_string(),
                anchor,
                Vec::new(),
            ));
        } else if let Some(r) = t.strip_prefix("<<:") {
            if let Some(last) = svcs.last_mut() {
                for a in r.split([',', '[', ']']) {
                    if let Some(a) = a.trim().strip_prefix('*') {
                        last.2.push(a.trim().to_string());
                    }
                }
            }
        }
    }
    svcs.iter()
        .filter_map(|(n, a, _)| {
            let a = a.as_ref()?;
            let by: Vec<String> = svcs
                .iter()
                .filter(|(o, _, m)| o != n && m.contains(a))
                .map(|(o, _, _)| o.clone())
                .collect();
            (!by.is_empty()).then(|| (n.clone(), by))
        })
        .collect()
}

fn relpath(path: &str, start: &str) -> String {
    let a = hydo_manifest::py::abspath(path);
    let b = hydo_manifest::py::abspath(start);
    let a: Vec<&str> = a.split('/').filter(|x| !x.is_empty()).collect();
    let b: Vec<&str> = b.split('/').filter(|x| !x.is_empty()).collect();
    let n = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<&str> = vec![".."; b.len() - n];
    parts.extend(&a[n..]);
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// `os.path.expanduser` for `~` and `~/...`.
fn expanduser(p: &str) -> String {
    if p == "~" || p.starts_with("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let home = home.trim_end_matches('/');
        return format!("{home}{}", &p[1..]);
    }
    p.to_string()
}

/// Python's `int(s)` of a str (whitespace, a sign, digits with single underscores).
fn py_int(s: &str) -> Option<i128> {
    let t = hydo_manifest::py::strip(s);
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if body.is_empty()
        || body.starts_with('_')
        || body.ends_with('_')
        || body.contains("__")
        || !body.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    let v: i128 = body.replace('_', "").parse().ok()?;
    Some(if neg { -v } else { v })
}

/// `int(x)` of a value.
fn int_of(v: &Y) -> Option<i128> {
    match v {
        Y::Int(i) => Some(*i),
        Y::Bool(b) => Some(i128::from(*b)),
        Y::Float(f) if f.is_finite() => Some(f.trunc() as i128),
        Y::Str(s) => py_int(s),
        _ => None,
    }
}

/// `"%s" % sorted(set(ints))` style: a Python list of ints.
fn int_list(v: &[i128]) -> String {
    format!(
        "[{}]",
        v.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    )
}

// ---------------------------------------------------------------- YAML output (hydo-build's subset)

/// The YAML form of a scalar: plain when it is safe, else JSON-quoted.
fn q_str(s: &str) -> String {
    let plain = match_dollar(plain_re(), s)
        && !matches!(
            s,
            "true" | "false" | "yes" | "no" | "null" | "True" | "False" | "~"
        )
        && !is_int_text(s);
    if plain {
        s.to_string()
    } else {
        dumps_str(s)
    }
}

/// `re.fullmatch(r"-?\d+", s)`.
fn is_int_text(s: &str) -> bool {
    let b = s.strip_prefix('-').unwrap_or(s);
    !b.is_empty() && b.chars().all(|c| c.is_ascii_digit())
}

fn q(v: &Y) -> String {
    match v {
        Y::Bool(b) => if *b { "true" } else { "false" }.into(),
        Y::Int(i) => i.to_string(),
        other => q_str(&pstr(other)),
    }
}

fn flow_list(xs: &[String]) -> String {
    format!(
        "[{}]",
        xs.iter().map(|x| q_str(x)).collect::<Vec<_>>().join(", ")
    )
}

/// A Compose value as JSON (Milestone 512, tentative number): maps, lists and scalars.
fn y_json(x: &Y) -> serde_json::Value {
    use serde_json::Value as J;
    match x {
        Y::Null => J::Null,
        Y::Bool(b) => J::Bool(*b),
        Y::Int(n) => serde_json::json!(*n as i64),
        Y::Seq(v) => J::Array(v.iter().map(y_json).collect()),
        Y::Map(m) => J::Object(m.iter().map(|(k, v)| (pstr(k), y_json(v))).collect()),
        other => J::String(pstr(other)),
    }
}

/// Compose's `shm_size` as a tmpfs size (Milestone 512, tentative number): a number of bytes, or
/// a number with `b`, `k`, `m` or `g` (and an optional `b` after it: `128mb`), in any case, as
/// Docker reads it; None when it is no size. A number of bytes becomes whole KiB, MiB or GiB
/// where it divides, else KiB rounded up.
fn shm_size(x: &Y) -> Option<String> {
    let t = pstr(x).trim().to_ascii_lowercase();
    let t = t.strip_suffix('b').map(str::to_string).unwrap_or(t);
    let (digits, unit) = match t.chars().last()? {
        c @ ('k' | 'm' | 'g') => (&t[..t.len() - 1], Some(c)),
        _ => (t.as_str(), None),
    };
    let digits = digits.trim();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok()?;
    if n == 0 {
        return None;
    }
    Some(match unit {
        Some(u) => format!("{n}{u}"),
        None if n.is_multiple_of(1 << 30) => format!("{}g", n >> 30),
        None if n.is_multiple_of(1 << 20) => format!("{}m", n >> 20),
        None => format!("{}k", n.div_ceil(1024)),
    })
}

fn flow_map(d: &[(&str, Y)]) -> String {
    format!(
        "{{{}}}",
        d.iter()
            .map(|(k, v)| format!("{k}: {}", q(v)))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn block(text: &str, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut o = String::from("|\n");
    for ln in text.trim_end_matches('\n').split('\n') {
        if !ln.is_empty() {
            o.push_str(&pad);
            o.push_str(ln);
        }
        o.push('\n');
    }
    o
}

fn comment(text: &str, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut o = String::new();
    for ln in text.split('\n') {
        if ln.is_empty() {
            o.push_str(&format!("{pad}#\n"));
        } else {
            o.push_str(&format!("{pad}# {ln}\n"));
        }
    }
    o
}

/// `a`, `a and b`, `a, b and c`.
/// Milestone 445 (tentative number): the packages that a command line installs, by the tool
/// that installs them (`apk add`, `apt-get install`, `apt install`, `yum install`, `dnf
/// install`): each package word after the tool up to the end of its command, without options.
fn installs_at_start(line: &str) -> Vec<(String, Vec<String>)> {
    let words: Vec<&str> = line
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .filter(|w| !w.is_empty())
        .collect();
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut i = 0;
    while i + 1 < words.len() {
        let tool = match (words[i], words[i + 1]) {
            ("apk", "add") => "apk add",
            ("apt-get", "install") => "apt-get install",
            ("apt", "install") => "apt install",
            ("yum", "install") => "yum install",
            ("dnf", "install") => "dnf install",
            _ => {
                i += 1;
                continue;
            }
        };
        let mut pkgs = Vec::new();
        let mut k = i + 2;
        while k < words.len() {
            let w = words[k];
            if matches!(w, "&&" | "||" | ";" | "|") || w.ends_with(';') {
                let p = w.trim_end_matches(';');
                if !p.is_empty() && !p.starts_with('-') && w != "&&" && w != "||" && w != "|" {
                    pkgs.push(p.to_string());
                }
                break;
            }
            if !w.starts_with('-') {
                pkgs.push(w.trim_matches(['"', '\'']).to_string());
            }
            k += 1;
        }
        if !pkgs.is_empty() {
            out.push((tool.to_string(), pkgs));
        }
        i = k;
    }
    out
}

fn and_words(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

// ---------------------------------------------------------------- images

/// 'redis:7.2.4', 'ghcr.io/x/y@sha256:..' -> (registry, repo, tag, digest).
pub fn parse_ref(r: &str) -> (String, String, Option<String>, Option<String>) {
    let mut r = hydo_manifest::py::strip(r).to_string();
    let mut digest = None;
    if let Some((a, d)) = r.clone().split_once('@') {
        r = a.to_string();
        digest = Some(d.to_string());
    }
    let mut tag = None;
    let last = r.rsplit('/').next().unwrap_or("").to_string();
    if last.contains(':') {
        let i = r.rfind(':').unwrap();
        tag = Some(r[i + 1..].to_string());
        r.truncate(i);
    }
    let parts: Vec<&str> = r.split('/').collect();
    let (reg, mut repo) = if parts.len() > 1
        && (parts[0].contains('.') || parts[0].contains(':') || parts[0] == "localhost")
    {
        (parts[0].to_string(), parts[1..].join("/"))
    } else {
        ("docker.io".to_string(), r.clone())
    };
    if reg == "docker.io" && !repo.contains('/') {
        repo = format!("library/{repo}");
    }
    if tag.is_none() && digest.is_none() {
        tag = Some("latest".into());
    }
    (reg, repo, tag, digest)
}

pub fn short_name(reg: &str, repo: &str) -> String {
    let r = if reg == "docker.io" {
        repo.strip_prefix("library/").unwrap_or(repo)
    } else {
        repo
    };
    if reg == "docker.io" {
        r.to_string()
    } else {
        format!("{reg}/{r}")
    }
}

fn file_stem(reg: &str, repo: &str, tag: Option<&str>, digest: Option<&str>) -> R<String> {
    let base = safe_dash(&short_name(reg, repo).replace('/', "-"));
    let t = match (tag, digest) {
        (Some(t), _) if !t.is_empty() => t.to_string(),
        (_, Some(d)) => d.split(':').nth(1).map(|h| h.chars().take(12).collect()).unwrap_or_default(),
        // the Python stopped here with a traceback (None.split)
        _ => {
            return err(format!(
                "image {}: the tag is empty (an unset variable in the Compose file?); give the image a tag",
                short_name(reg, repo)
            ))
        }
    };
    Ok(format!("{base}-{}", safe_dash(&t)))
}

/// `re.sub(r"[^A-Za-z0-9._-]", "-", s)`.
fn safe_dash(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The lock entry of an image built locally (`local_build: true`), without platforms: the
/// fields a registry image's entry has (M214).
pub fn local_entry(r: &str) -> Result<Y, ComposeError> {
    file_entry(r, "local_build")
}

/// The platform entry whose image settings (`config`) a service takes: linux/amd64's, or
/// linux/arm64's for an image with only an arm64 build (an image pushed from a Mac).
fn settings_platform(plat: &Y) -> Y {
    plat.get("amd64")
        .filter(|x| x.truthy())
        .or_else(|| plat.get("arm64").filter(|x| x.truthy()))
        .cloned()
        .unwrap_or(Y::Map(vec![]))
}

/// The lock entry of an image saved from the local Docker (`from_docker: true`, `--from-docker`,
/// Milestone 320), without platforms.
pub fn docker_entry(r: &str) -> Result<Y, ComposeError> {
    file_entry(r, "from_docker")
}

fn file_entry(r: &str, flag: &str) -> Result<Y, ComposeError> {
    let (reg, repo, tag, digest) = parse_ref(r);
    file_stem(&reg, &repo, tag.as_deref(), digest.as_deref())?;
    Ok(Y::Map(vec![
        (Y::s("ref"), Y::s(r)),
        (Y::s("name"), Y::Str(short_name(&reg, &repo))),
        (Y::s("tag"), opt_y(tag)),
        (Y::s("index_digest"), opt_y(digest)),
        (Y::s("registry"), Y::s(&reg)),
        (Y::s("repo"), Y::s(&repo)),
        (Y::s("platforms"), Y::Map(Vec::new())),
        (Y::s(flag), Y::Bool(true)),
    ]))
}

fn opt_y(v: Option<String>) -> Y {
    v.map(Y::Str).unwrap_or(Y::Null)
}

// ---------------------------------------------------------------- the conversion

/// A group's name from an image reference (Milestone 374): the last part of its repository, in
/// the manifest's alphabet (`ghcr.io/microsoft/garnet:2.2.14` gives `garnet`), else `nodes`.
fn group_name_of_image(image: &str) -> String {
    let repo = image.split('@').next().unwrap_or_default();
    let last = repo.rsplit('/').next().unwrap_or_default();
    let last = last.split(':').next().unwrap_or_default();
    let mut n: String = last
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    n = n.trim_matches('_').to_string();
    if !n.starts_with(|c: char| c.is_ascii_lowercase()) {
        n = if n.is_empty() {
            "nodes".into()
        } else {
            format!("g_{n}")
        };
    }
    n
}

/// The start of [`renamed_note`]'s words.
const RENAMED: &str = "renamed ";

/// Milestone 558 (tentative number): the note of the Compose services that the import renamed
/// ((Compose name, hydo name) of each service, [`svc_name`]), or None when it renamed none.
fn renamed_note(names: &[(String, String)]) -> Option<String> {
    let r: Vec<String> = names
        .iter()
        .filter(|(c, h)| c != h)
        .map(|(c, h)| shown_name(h, c))
        .collect();
    let first = names.iter().find(|(c, h)| c != h)?;
    Some(format!(
        "{RENAMED}{} {}, because a hydo service name has only lowercase letters, digits and `_`: {}. Fault tokens (K={}@3+1), hydo's messages and the test's commands use the hydo name; the Compose name still resolves through /etc/hosts",
        r.len(),
        if r.len() == 1 { "service" } else { "services" },
        r.join(", "),
        first.1
    ))
}

/// Milestone 558 (tentative number): a service's name in a message: its hydo name, and its
/// Compose name in brackets when the import renamed it (`api_worker (Compose: api-worker)`).
fn shown_name(hydo: &str, compose: &str) -> String {
    if hydo.is_empty() || hydo == compose {
        compose.to_string()
    } else {
        format!("{hydo} (Compose: {compose})")
    }
}

/// `svc_name(n)`: a valid hydo service name for a Compose service name.
fn svc_name(n: &str) -> String {
    let s: String = n
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || !s.starts_with(|c: char| c.is_ascii_lowercase()) {
        format!("s_{s}")
    } else {
        s
    }
}

/// command/entrypoint: a list as is; a string split into words as Compose does (no shell).
fn words(v: Option<&Y>, wh: &str) -> R<Option<Vec<String>>> {
    match v {
        None | Some(Y::Null) => Ok(None),
        Some(Y::Seq(a)) => Ok(Some(a.iter().map(|x| unesc(&pstr(x))).collect())),
        Some(o) => match shlex::split(&pstr(o)) {
            Ok(w) => Ok(Some(w.iter().map(|x| unesc(x)).collect())),
            Err(e) => err(format!("{wh}: cannot split {} into words ({e})", repr(o))),
        },
    }
}

fn unesc(s: &str) -> String {
    s.replace("$$", "$")
}

/// Compose durations: 30s, 1m30s, 500ms, 1h -> seconds (an int, at least 1).
fn duration_s(v: Option<&Y>, default: i128) -> R<i128> {
    let v = match v {
        None | Some(Y::Null) => return Ok(default),
        Some(v) => v,
    };
    if let Y::Int(i) = v {
        return Ok(if *i > 100000 {
            (i / 1_000_000_000).max(1)
        } else {
            *i
        });
    }
    if let Y::Bool(b) = v {
        return Ok(i128::from(*b));
    }
    let s = pstr(v);
    let s = hydo_manifest::py::strip(&s);
    let cs: Vec<char> = s.chars().collect();
    let mut tot = 0.0f64;
    let mut i = 0;
    while i < cs.len() {
        if !(cs[i].is_ascii_digit() || cs[i] == '.') {
            i += 1;
            continue;
        }
        let st = i;
        while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
            i += 1;
        }
        let num: String = cs[st..i].iter().collect();
        let rest: String = cs[i..].iter().collect();
        let mut mult = 1.0;
        for (u, m) in [
            ("us", 1e-6),
            ("ms", 1e-3),
            ("s", 1.0),
            ("m", 60.0),
            ("h", 3600.0),
        ] {
            if rest.starts_with(u) {
                mult = m;
                i += u.len();
                break;
            }
        }
        let n: f64 = num
            .parse()
            .map_err(|_| ComposeError(format!("could not convert string to float: '{num}'")))?;
        tot += n * mult;
    }
    Ok((round_half_even(tot) as i128).max(1))
}

/// Python's `round()` of a float to an int (ties to even).
fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

/// `mem_limit`-style sizes -> MiB.
fn mem_mib(v: Option<&Y>) -> R<Option<i128>> {
    let v = match v {
        None | Some(Y::Null) => return Ok(None),
        Some(v) => v,
    };
    match v {
        Y::Int(i) => return Ok(Some(i.div_euclid(1 << 20))),
        Y::Bool(b) => return Ok(Some(i128::from(*b) >> 20)),
        _ => {}
    }
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| re(r"^\s*([\d.]+)\s*([bkmg]?)i?b?\s*$"));
    let s = pstr(v).to_lowercase();
    let Some(c) = r.captures(&s) else {
        return Ok(None);
    };
    let n: f64 = c[1]
        .parse()
        .map_err(|_| ComposeError(format!("could not convert string to float: '{}'", &c[1])))?;
    let f = match &c[2] {
        "" | "b" => 1.0 / (1u64 << 20) as f64,
        "k" => 1.0 / 1024.0,
        "m" => 1.0,
        _ => 1024.0,
    };
    Ok(Some((n * f).trunc() as i128))
}

#[derive(Clone, Debug, Default)]
struct Mount {
    src: Option<String>,
    tmpfs: bool,
    dst: String,
    copy_up: bool,
    size: Option<String>,
    /// `owner: user` (Milestone 495, tentative number): the folder on the data disk is given to
    /// the service's user while it is empty
    owner_user: bool,
}

impl Mount {
    fn src(src: &str, dst: &str, copy_up: bool) -> Mount {
        Mount {
            src: Some(src.into()),
            dst: dst.into(),
            copy_up,
            ..Default::default()
        }
    }

    fn tmpfs(dst: &str, size: Option<String>) -> Mount {
        Mount {
            tmpfs: true,
            dst: dst.into(),
            size,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
enum Img {
    One(String),
    Two(String, String),
}

#[derive(Clone, Debug)]
struct Svc {
    name: String,
    compose: String,
    comments: Vec<String>,
    info: Y,
    image: Img,
    image_ref: String,
    entrypoint: Option<Vec<String>>,
    cmd: Option<Vec<String>>,
    job: Option<Vec<String>>,
    env: Vec<(String, String)>,
    workdir: Option<String>,
    user: Option<String>,
    port: Option<i128>,
    listen: Vec<i128>,
    addr: String,
    noaddr: bool,
    depends_on: Vec<String>,
    /// `start_after: started`: Compose's short form of `depends_on`, or its long form with
    /// condition service_started for every dependency (M202, M204).
    start_started: bool,
    /// Why the service starts as it does, for the import's printed summary (M204).
    start_why: String,
    /// Milestone 556 (tentative number): `start_after: started` because it is a node of one
    /// cluster ([`start::Plan::peers`]), not because of `depends_on`.
    start_peer: bool,
    setup: Option<String>,
    ready: String,
    ready_timeout: Option<i128>,
    recovery_false: bool,
    /// The Compose restart policy, in its words (`restart:` or `deploy.restart_policy`), M134.
    restart: Option<String>,
    mounts: Vec<Mount>,
    /// `x-hydo-origin` (M243): the comment lines that say where the service came from.
    origin: Vec<String>,
    /// `x-hydo-env-file` (M243): `env_file:`.
    env_file: Option<String>,
    /// `x-hydo-setup` (M243): commands before the jobs' commands in `setup:`.
    setup_pre: Option<String>,
    /// Milestone 445 (tentative number): the service runs as a user other than root, whose
    /// programs may open their own output again (`/proc/self/fd/2`): `setup:` makes the
    /// service's output file writable for it, as runc gives a container's output to its user.
    log_user: bool,
    /// The user that is not root and owns the service's empty data folders (Milestone 495,
    /// tentative number), for the comment
    owner_name: Option<String>,
    /// `x-hydo-job` (M243): `init`, `provision` or `cron`.
    job_kind: Option<String>,
    /// Milestone 435: a one-shot container that no service waits for ([`start`]): why it is one
    /// and where its command runs. Its command runs once, with a mark on the data disk.
    once: Option<String>,
    /// Built locally (`build:`, not a published image of the registry or the lock): the
    /// arguments of `docker build` after `-t <tag>`, relative to the output's folder, where
    /// fetch-images.sh runs (M214).
    build: Option<Vec<String>>,
    /// Saved from the local Docker (`--from-docker`, a lock entry with `from_docker: true`):
    /// fetch-images.sh saves it again where its file is missing (Milestone 320).
    from_docker: bool,
    /// A named or anonymous volume of the Compose file, or a `VOLUME` of the image, holds its
    /// data, also when the mount was not added (Milestone 363: the workload's placeholder aims at
    /// such a service).
    keeps_data: bool,
    /// The port came from the image's first `EXPOSE` (no `ports:`), Milestone 367.
    port_expose: bool,
    /// `--upgrade-to <service>=<image>` (Milestone 392): the other versions of the service, each
    /// an image pinned in the lock file as the service's own.
    versions: Vec<SvcVersion>,
    /// Compose's `ulimits:` (Milestone 428): (limit, soft, hard), as `ulimits:` of hydo.yaml.
    ulimits: Vec<hydo_manifest::ulimits::Limit>,
    /// Compose's `sysctls:` (Milestone 512, tentative number), as `sysctls:` of hydo.yaml.
    sysctls: Vec<hydo_manifest::sysctls::Setting>,
    /// The image starts s6-overlay's `/init` ([`starts_s6_overlay`]): `pid_namespace: true`
    /// (Milestone 443, tentative number).
    pid_namespace: bool,
    /// Milestone 558 (tentative number): the command of the service's start that starts a daemon
    /// through systemctl ([`systemctl_start_of`]), the other reason for `pid_namespace: true`.
    pid_systemctl: Option<String>,
    /// Milestone 488 (tentative number): the service's own host name with network: bridge,
    /// Compose's `hostname:` or else its Compose name, when it is not the hydo name; with its
    /// reason for the comment.
    hostname: Option<(String, &'static str)>,
}

/// One other version of an imported service (`--upgrade-to`, Milestone 392).
#[derive(Clone, Debug)]
struct SvcVersion {
    /// The version's name: the image's tag.
    name: String,
    info: Y,
    image: Img,
    image_ref: String,
}

/// The options of one import.
#[derive(Clone, Debug, Default)]
pub struct Opts {
    pub env_files: Vec<String>,
    pub profiles: Vec<String>,
    pub use_env: bool,
    pub no_resolve: bool,
    pub no_addr: bool,
    pub network: Option<String>,
    pub name: Option<String>,
    pub images_dir: Option<String>,
    pub lock: Option<String>,
    /// The `guest.clock_start` written (`HYDO_INIT_CLOCK_START`); None: today at 00:00 UTC.
    pub clock_start: Option<i64>,
    /// `--no-build`: never run Docker for a `build:` service (M214).
    pub no_build: bool,
    /// `--docker CLI`: the Docker CLI to build with (else docker, else podman).
    pub docker: Option<String>,
    /// `--from-docker`: an image whose registry refuses or cannot be reached is saved from the
    /// local Docker instead, and pinned by the saved file's digest (Milestone 320).
    pub from_docker: bool,
    /// `--upgrade-to <service>=<image>` (Milestone 392, repeatable): the image of another version
    /// of a service, resolved and pinned as the service's own; the manifest gets `version:` and
    /// `versions:`, so that `U=<service>@<step>:<tag>` switches the service to it.
    pub upgrade_to: Vec<(String, String)>,
    /// `--base FILE` (Milestone 483): the manifest that the earlier import wrote, for a manifest
    /// that has no record of it (`.<name>.generated`, written since Milestone 483).
    pub base: Option<String>,
    /// `--replace` (Milestone 483): write the new import over the manifest, without a merge; the
    /// earlier file is kept as `<name>.before-import`.
    pub replace: bool,
    /// Set by `hydo k8s` (M243): the document comes from Kubernetes manifests, not from a
    /// Compose file, and its `x-hydo-*` keys carry what Compose cannot say.
    pub origin: Option<Origin>,
}

/// Where a document that is not a Compose file came from (`hydo k8s`, M243). Its services may
/// carry `x-hydo-*` keys, which only such an import reads (a Compose file's `x-` keys stay
/// ignored): `x-hydo-origin` (comment lines in place of "Compose service <name>"),
/// `x-hydo-comments`, `x-hydo-ready` (a `ready:` command; `{addr}` and `{svc}` are filled in),
/// `x-hydo-ready-timeout`, `x-hydo-ready-from`, `x-hydo-setup` (commands before the jobs' in
/// `setup:`), `x-hydo-env-file` (`env_file:`), `x-hydo-job` (`init`, `provision` or `cron`),
/// `x-hydo-start-after: started`, and `x-hydo-copy-up: false` on a long-form volume. At the top:
/// `x-hydo-groups` and `x-hydo-provision`.
#[derive(Clone, Debug, Default)]
pub struct Origin {
    /// The document, shaped as a Compose file.
    pub doc: Y,
    /// The command that writes the file, for its header (`hydo k8s`).
    pub tool: String,
    /// What the services come from, for the header.
    pub from: String,
    /// The same in a few words, for `description:` and fetch-images.sh.
    pub title: String,
    /// Where every mapping is explained.
    pub reference: String,
    /// The conversion's warnings (key, text) and notes, before the importer's own.
    pub warnings: Vec<(String, String)>,
    pub notes: Vec<String>,
}

pub struct Importer<'a> {
    cpath: String,
    cdir: String,
    out: String,
    /// `--out` as given (the header's commands name the output's folder through it)
    out_arg: String,
    odir: String,
    o: Opts,
    bridge: bool,
    pub w: Warn,
    notes: Vec<String>,
    interp: Interp,
    doc: Y,
    lock_path: String,
    lock: Y,
    pub lock_dirty: bool,
    reg: &'a mut dyn registry::Registry,
    names: Vec<(String, String)>,
    addr: Vec<(String, String)>,
    hosts: Vec<(String, Vec<String>)>,
    bind_files: Vec<(String, String)>,
    /// Milestone 499 (tentative number): files that the import writes into the root itself
    /// (`root.text`): a Compose secret from an environment variable
    texts: Vec<(String, String)>,
    /// Milestone 505 (tentative number): the example that stands for the missing `.env` beside
    /// the Compose file, and the variables whose placeholders got test secrets, for a bind of
    /// that `.env` into a service
    dot_example: Option<(String, Vec<(String, String)>)>,
    /// Milestone 505 (tentative number): the variables that the documentation has a person
    /// write into the missing `.env` beside the Compose file, which has no example
    docs_env: Option<(String, Vec<(String, String)>)>,
    /// Milestone 505 (tentative number): commands of a service's `setup:` that put a file of
    /// the root on the data disk once (an env file that the program writes)
    seeds: Vec<(String, String)>,
    data_dirs: Vec<String>,
    /// several services each have their own named volume on /data: mount each on its /data
    own_data: bool,
    /// some service has a volume on the data disk (Milestone 427)
    data_used: bool,
    /// why `own_data` is on, for the note
    own_data_why: &'static str,
    ram: i128,
    data_mib: i128,
    cpu: Option<String>,
    /// Milestone 512 (tentative number): the first service that runs as a user that is not
    /// root and listens on a port below 1024: (service, user, port), for
    /// `guest.container_sysctls: true`.
    low_port: Option<(String, String, i128)>,
    svcs: Vec<Svc>,
    /// Every service's names, image, first published port and words, for the ports of the
    /// services without `ports:` (Milestone 407, [`ports`]).
    peers: Vec<ports::Peer>,
    /// The Docker CLI found for local builds, looked for once (M214).
    docker: Option<localbuild::Docker>,
    /// Milestone 435: the start order and the one-shot jobs that the Compose file does not say.
    start: start::Plan,
    /// Milestone 437 (tentative number): the services that only hold settings for others (a
    /// YAML anchor that other services merge), with the services that merge them.
    anchors: Vec<(String, Vec<String>)>,
}

fn lookup<'a>(v: &'a [(String, String)], k: &str) -> Option<&'a String> {
    v.iter().find(|(x, _)| x == k).map(|(_, v)| v)
}

impl<'a> Importer<'a> {
    /// A file of the output's folder as the header's commands name it ([`in_out_dir`]).
    fn out_dir_file(&self, file: &str) -> String {
        in_out_dir(&self.out_arg, file)
    }

    pub fn new(
        compose_path: &str,
        out_path: &str,
        o: Opts,
        reg: &'a mut dyn registry::Registry,
    ) -> Importer<'a> {
        let cpath = hydo_manifest::py::abspath(compose_path);
        let out = hydo_manifest::py::abspath(out_path);
        let bridge = o.network.as_deref().unwrap_or("bridge") == "bridge" && !o.no_addr;
        Importer {
            cdir: hydo_manifest::py::dirname(&cpath),
            odir: hydo_manifest::py::dirname(&out),
            cpath,
            out,
            out_arg: out_path.to_string(),
            o,
            bridge,
            w: Warn::default(),
            notes: Vec::new(),
            interp: Interp::new(Vec::new(), Vec::new(), false),
            doc: Y::Null,
            lock_path: String::new(),
            lock: Y::Map(Vec::new()),
            lock_dirty: false,
            reg,
            names: Vec::new(),
            addr: Vec::new(),
            hosts: Vec::new(),
            bind_files: Vec::new(),
            texts: Vec::new(),
            dot_example: None,
            docs_env: None,
            seeds: Vec::new(),
            data_dirs: Vec::new(),
            own_data: false,
            data_used: false,
            own_data_why: "",
            ram: 256,
            data_mib: 256,
            cpu: None,
            low_port: None,
            svcs: Vec::new(),
            peers: Vec::new(),
            docker: None,
            start: start::Plan::default(),
            anchors: Vec::new(),
        }
    }

    pub fn lock_path(&self) -> &str {
        &self.lock_path
    }

    pub fn services(&self) -> usize {
        self.svcs.len()
    }

    /// One line per service: how hydo starts it and why (M204), in the start order `order` (the
    /// names of the written manifest, `hydo_manifest::service_order`).
    pub fn start_lines(&self, order: &[String]) -> Vec<String> {
        order
            .iter()
            .filter_map(|n| self.svcs.iter().find(|s| s.name == *n))
            .enumerate()
            .map(|(i, s)| {
                if let Some(o) = self.start.once_of(&s.compose) {
                    return format!(
                        "{}: a one-shot job (Milestone 435: {}): it idles, and its command runs {}",
                        s.name,
                        o.why,
                        start::where_words(o, &|x| self.shown(x))
                    );
                }
                let how = if i == 0 {
                    "starts first".to_string()
                } else if s.start_started {
                    format!(
                        "starts once the services before it have started (start_after: started): {}",
                        s.start_why
                    )
                } else if !s.start_why.is_empty() {
                    format!(
                        "starts when the services before it are ready (start_after: ready): {}",
                        s.start_why
                    )
                } else {
                    "starts when the services before it are ready (start_after: ready, the default; it has no depends_on)".to_string()
                };
                let restart = match s.restart.as_deref() {
                    Some(r) if r != "no" => format!(
                        "; restart: {r} also while it starts (a crash before it is ready, for example because a dependency is not ready yet, restarts it as Docker does)"
                    ),
                    _ => String::new(),
                };
                format!("{}: {how}{restart}", s.name)
            })
            .collect()
    }

    // ------------------------------------------------------------ top

    fn load(&mut self) -> R<()> {
        if let Some(o) = &self.o.origin {
            // a converted document (hydo k8s): no file to read, no variables to interpolate
            self.doc = o.doc.clone();
            for (k, t) in o.warnings.clone() {
                self.w.warn(&k, t);
            }
            self.notes.extend(o.notes.clone());
            if !self
                .doc
                .get("services")
                .is_some_and(|s| s.is_map() && s.truthy())
            {
                return err("no workload to import (no Deployment, StatefulSet, DaemonSet, Job, CronJob or Pod)");
            }
            return Ok(());
        }
        let text = read_text(&self.cpath)?;
        let doc = if self.cpath.ends_with(".json") {
            let v: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| ComposeError(format!("{}: {e}", self.cpath)))?;
            pyval::from_json(&v)
        } else {
            yaml::safe_load(&text).map_err(|e| ComposeError(format!("{}: {e}", self.cpath)))?
        };
        let ok = doc
            .get("services")
            .is_some_and(|s| s.is_map() && s.truthy());
        if !ok {
            return err(format!(
                "{}: no services: mapping (is this a Compose file?)",
                self.cpath
            ));
        }
        let mut envf: Vec<(String, String)> = Vec::new();
        let mut from_example: Option<String> = None;
        let dot = join(&self.cdir, ".env");
        let files = if !self.o.env_files.is_empty() {
            self.o.env_files.clone()
        } else if Path::new(&dot).is_file() {
            vec![dot]
        } else if let Some(ex) = example_beside(&dot)
            .or_else(|| example_by_compose(&dot, &self.cpath))
            .filter(|_| uses_variables(&text))
        {
            // Milestone 479 (tentative number): only for a file that uses a variable; Docmost's
            // and PhotoPrism's use none, and the warning only hid the others
            // Milestone 437 (tentative number): the project's guide copies its example to .env
            // (Twenty's and Chatwoot's do), and Compose without it leaves each ${VAR} empty
            self.w.warn(
                ".env",
                format!(
                    "no .env beside the Compose file: the variables come from {}, which the project's guide copies to .env; check its values (passwords, secrets) in hydo/hydo.yaml",
                    relpath(&ex, &self.cdir)
                ),
            );
            from_example = Some(ex.clone());
            vec![ex]
        } else {
            // Milestone 505 (tentative number): no example, but a guide that writes `.env`
            // line by line (Zipline's README: `echo "POSTGRESQL_PASSWORD=$(openssl rand ...)" >
            // .env`, then `CORE_SECRET`): those variables, with test values
            let docs = secret_docs(&self.cdir, &text);
            let made = env_from_docs(".env", &docs);
            if !made.is_empty() {
                let names: Vec<&str> = made.iter().map(|(k, _)| k.as_str()).collect();
                self.w.warn(
                    ".env",
                    format!(
                        "no .env beside the Compose file and no example of it: the project's guide has a person write {} into it; each got a test value (check them in hydo/hydo.yaml)",
                        names.join(", ")
                    ),
                );
                envf.extend(made.iter().cloned());
                self.docs_env = Some((dot.clone(), made));
            }
            Vec::new()
        };
        let shell: Vec<(String, String)> = std::env::vars_os()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect();
        // Milestone 535 (tentative number): Compose interpolates the values of `.env` from the
        // lines above (of this file and of the files before it) and the shell
        // ([`Interp::expand_env_value`])
        let mut dotenv = Interp::new(envf, shell.clone(), self.o.use_env);
        for f in files {
            let (e, _) = parse_env_file(&f, true)?;
            let rel = relpath(&f, &self.cdir);
            for (k, v, literal) in e {
                let v = dotenv.expand_env_value(&v, literal, &format!("{rel}: {k}"), &mut self.w);
                if let Some(x) = dotenv.env.iter_mut().find(|(a, _)| *a == k) {
                    x.1 = v;
                } else {
                    dotenv.env.push((k, v));
                }
            }
        }
        let mut envf = std::mem::take(&mut dotenv.env);
        // Milestone 479 (tentative number): the texts that say how a secret is made, for the
        // test secrets of placeholders and of unset variables
        let docs = secret_docs(&self.cdir, &text);
        // Milestone 505 (tentative number): a placeholder of the application's own secret in
        // the example that stands for `.env` gets its test secret here, under the variable's
        // own name, so that every service and a bind of the file see one value. Before, each
        // service's variable got its own (LinkAce's `MEILISEARCH_KEY=ChangeThisToASecurePassword!`
        // became Meilisearch's test `MEILI_MASTER_KEY` while the app's `.env` kept the text).
        if let Some(ex) = &from_example {
            let mut changed = Vec::new();
            for (k, v) in envf.iter_mut() {
                if interp::own_secret_name(k) && interp::placeholder(v) {
                    let (t, how) = interp::documented_secret(k, Some(v), &docs);
                    self.w.warn(
                        ".env",
                        format!(
                            "{k} is the placeholder {v:?} in {}, which the guide has a person replace; it became the test secret {t}{how}",
                            relpath(ex, &self.cdir)
                        ),
                    );
                    *v = t;
                    changed.push((k.clone(), v.clone()));
                }
            }
            self.dot_example = Some((ex.clone(), changed));
        }
        self.interp = Interp::new(envf, shell, self.o.use_env);
        self.interp.docs = docs;
        self.interp.database = database_hint(&doc);
        // Milestone 543 (tentative number): the variables that nothing sets whose empty value
        // the Compose file shows to break a service, before any use of them
        self.interp.plan_needs(&doc);
        self.doc = self.interp.walk(&doc, "compose", &mut self.w)?;
        self.anchors = anchor_services(&text);
        for k in self.doc.iter_keys() {
            let ks = pstr(&k);
            if matches!(
                ks.as_str(),
                "services" | "volumes" | "networks" | "name" | "version" | "secrets"
            ) || ks.starts_with("x-")
            {
                continue;
            }
            if ks == "configs" {
                self.w.warn(
                    "configs",
                    "top-level configs: not supported; use bind mounts of the files".into(),
                );
            } else if ks == "include" {
                self.w.warn(
                    "include",
                    "include: is not followed; merge the files first (`docker compose config`)"
                        .into(),
                );
            } else {
                self.w.warn(&ks, format!("top-level {ks}: ignored"));
            }
        }
        if let Some(v) = self.doc.get("version") {
            self.notes.push(format!(
                "version: {} ignored (the Compose specification has no versions)",
                pstr(v)
            ));
        }
        Ok(())
    }

    fn lock_load(&mut self) {
        self.lock_path = match &self.o.lock {
            Some(l) if !l.is_empty() => l.clone(),
            _ => join(&self.odir, "hydo-compose.lock.json"),
        };
        self.lock = std::fs::read(&self.lock_path)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .map(|v| pyval::from_json(&v))
            .and_then(|v| v.get("images").cloned())
            .filter(Y::is_map)
            .unwrap_or(Y::Map(Vec::new()));
        self.lock_dirty = false;
    }

    /// `docker build`'s arguments (after `-t <tag>`) for a Compose `build:`: a context, or a
    /// mapping with `context:`, `dockerfile:`, `args:`, `target:`, `labels:`, `network:`,
    /// `extra_hosts:`, `shm_size:`, `no_cache:` and `pull:` (M214; before, only the context,
    /// `dockerfile:` and `target:`). The paths are relative to the output directory, where
    /// fetch-images.sh runs. The platform is the guest's (`--platform`, added when it runs), so
    /// `platforms:` is not passed. The second list names the keys that are not passed.
    fn build_args(&self, b: &Y) -> (Vec<String>, Vec<String>) {
        let (ctx, file, target) = if b.is_map() {
            let opt = |k: &str| b.get(k).filter(|v| v.truthy()).map(pstr);
            (
                opt("context").unwrap_or_else(|| ".".into()),
                opt("dockerfile"),
                opt("target"),
            )
        } else {
            (pstr(b), None, None)
        };
        let local = |p: &str| {
            if p.contains("://") || p.starts_with("git@") {
                p.to_string()
            } else {
                relpath(&join(&self.cdir, p), &self.odir)
            }
        };
        let cdir = local(&ctx);
        let mut a: Vec<String> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        if let Some(f) = file {
            // dockerfile: is relative to the context
            let f = if cdir.contains("://") || f.starts_with('/') {
                f
            } else {
                relpath(&join(&join(&self.cdir, &ctx), &f), &self.odir)
            };
            a.push("-f".into());
            a.push(f);
        }
        if let Some(t) = target {
            a.push("--target".into());
            a.push(t);
        }
        // KEY=VALUE pairs of a mapping or a list; a key without a value stays bare (args: Docker
        // then takes the value from its own environment)
        let pairs = |v: &Y, sep: &str| -> Vec<String> {
            match v {
                Y::Map(m) => m
                    .iter()
                    .map(|(k, v)| match v {
                        Y::Null => pstr(k),
                        _ => format!("{}{sep}{}", pstr(k), pstr(v)),
                    })
                    .collect(),
                Y::Seq(l) => l.iter().map(pstr).collect(),
                _ => Vec::new(),
            }
        };
        for (key, flag, sep) in [
            ("args", "--build-arg", "="),
            ("labels", "--label", "="),
            ("extra_hosts", "--add-host", ":"),
        ] {
            for x in pairs(b.getn(key), sep) {
                a.push(flag.into());
                a.push(x);
            }
        }
        for (key, flag) in [("network", "--network"), ("shm_size", "--shm-size")] {
            if let Some(v) = b.get(key).filter(|v| v.truthy()) {
                a.push(flag.into());
                a.push(pstr(v));
            }
        }
        for (key, flag) in [("no_cache", "--no-cache"), ("pull", "--pull")] {
            if b.getn(key).truthy() {
                a.push(flag.into());
            }
        }
        for k in b.iter_keys().iter().filter(|_| b.is_map()).map(pstr) {
            let known = [
                "context",
                "dockerfile",
                "target",
                "args",
                "labels",
                "extra_hosts",
                "network",
                "shm_size",
                "no_cache",
                "pull",
                "platforms",
                "tags",
                "cache_from",
                "cache_to",
            ];
            if !known.contains(&k.as_str()) {
                skipped.push(k);
            }
        }
        a.push(cdir);
        (a, skipped)
    }

    /// The services that run one image, two or more each, in service order: by the image's
    /// digest for each architecture (a manifest names one config digest, which hydo-build shares
    /// a tree by), else by its file (an image not resolved to a digest). Milestone 324: four
    /// services of one 1.2 GB image gave four copies of its root, and the root did not fit in the
    /// Mac's guest RAM.
    fn shared_images(&self) -> Vec<(String, Vec<String>)> {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for s in &self.svcs {
            let plat = s.info.getn("platforms");
            let digests: Vec<String> = ["amd64", "arm64"]
                .iter()
                .map(|a| plat.getn(a).getn("digest"))
                .filter(|d| d.truthy())
                .map(pstr)
                .collect();
            let key = if digests.is_empty() {
                match &s.image {
                    Img::One(a) | Img::Two(a, _) => a.clone(),
                }
            } else {
                digests.join(" ")
            };
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push(s.name.clone()),
                None => groups.push((key, vec![s.name.clone()])),
            }
        }
        groups.retain(|g| g.1.len() > 1);
        groups
    }

    /// Milestone 374: the services of one image and one role (the same entrypoint and command; no
    /// one-shot job), two or more, in service order, each with a group name made from the image's
    /// name. They are the nodes of a cluster, which talk to each other although Compose names no
    /// `depends_on` between them: Garnet's six nodes got no network fault between them (open item
    /// 192). Services that a converted document's `x-hydo-groups` already groups are left out.
    fn role_groups(&self) -> Vec<(String, Vec<String>)> {
        let grouped: Vec<String> = as_list(self.doc.get("x-hydo-groups"))
            .iter()
            .flat_map(|g| as_list(g.get("services")))
            .filter_map(|m| self.name_of(&pstr(&m)).cloned())
            .collect();
        let mut roles: Vec<(String, Vec<String>)> = Vec::new();
        for s in &self.svcs {
            if s.job.is_some() || s.job_kind.is_some() || grouped.contains(&s.name) {
                continue;
            }
            let key = format!("{}\0{:?}\0{:?}", s.image_ref, s.entrypoint, s.cmd);
            match roles.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push(s.name.clone()),
                None => roles.push((key, vec![s.name.clone()])),
            }
        }
        roles.retain(|g| g.1.len() > 1);
        let mut used: Vec<String> = as_list(self.doc.get("x-hydo-groups"))
            .iter()
            .map(|g| svc_name(&pstr(g.getn("name"))))
            .collect();
        let mut out = Vec::new();
        for (key, names) in roles {
            let image = key.split('\0').next().unwrap_or_default();
            let base = group_name_of_image(image);
            let mut name = base.clone();
            let mut k = 2;
            while used.contains(&name) {
                name = format!("{base}_{k}");
                k += 1;
            }
            used.push(name.clone());
            out.push((name, names));
        }
        out
    }

    /// One line per group that the import wrote (Milestone 374), for the printed summary.
    pub fn group_lines(&self) -> Vec<String> {
        self.role_groups()
            .into_iter()
            .map(|(g, names)| {
                format!(
                    "{} run one image with one command: the group {g} (groups:) with links: all, \
                     so the explorer cuts the links between them (with network: bridge it cuts \
                     only the links that depends_on names) and the tokens can aim at the group \
                     (K={g}.majority@...)",
                    and_words(&names)
                )
            })
            .collect()
    }

    /// Milestone 367: services of one image whose port and readiness check both came from the
    /// image's first `EXPOSE`. The SeaweedFS import gave eight servers of one image 7333 (WebDAV,
    /// which none of them ran); a service that runs another command of the image listens
    /// elsewhere. One warning per image and port, and a comment on each such service.
    fn warn_one_expose(&mut self) {
        let mut groups: Vec<(String, i128, Vec<String>)> = Vec::new();
        for s in self
            .svcs
            .iter()
            .filter(|s| s.port_expose && s.job.is_none())
        {
            let Some(p) = s.port else { continue };
            match groups.iter_mut().find(|g| g.0 == s.image_ref && g.1 == p) {
                Some(g) => g.2.push(s.name.clone()),
                None => groups.push((s.image_ref.clone(), p, vec![s.name.clone()])),
            }
        }
        // services that run one command of the image listen where the image says: only a group
        // whose services run other commands is named
        let runs = |n: &str| {
            self.svcs
                .iter()
                .find(|s| s.name == n)
                .map(|s| (s.entrypoint.clone(), s.cmd.clone()))
        };
        let groups: Vec<(String, i128, Vec<String>)> = groups
            .into_iter()
            .filter(|g| g.2.len() > 1 && g.2.iter().any(|n| runs(n) != runs(&g.2[0])))
            .collect();
        for (image, port, names) in groups {
            let note = format!(
                "the port {port} and its readiness check come from the first EXPOSE of {image}, \
                 which {} share: a service that runs another command of the image listens on \
                 its own port; give each its ports: in the Compose file, or write its port: \
                 and ready: here",
                and_words(&names)
            );
            for s in self.svcs.iter_mut().filter(|s| names.contains(&s.name)) {
                s.comments.push(note.clone());
            }
            self.w.warn(
                "ports",
                format!(
                    "{}: one port, {port}, from the image's first EXPOSE ({image}) for every \
                     service of the image; check each service's port: and ready:",
                    and_words(&names)
                ),
            );
        }
    }

    /// `root.share_images: true`, with a comment that names the services of each image and says
    /// what the key does, when services share an image. Milestone 324 wrote it commented out,
    /// because services of one shared tree once met one lock file in `/tmp`; Milestone 331 found
    /// that every image service had the guest's `/tmp` then, shared or not, and gave each its own.
    fn share_images_lines(&self) -> String {
        let groups = self.shared_images();
        if groups.is_empty() {
            return String::new();
        }
        let mut text = String::new();
        for (_, names) in &groups {
            let image_ref = self
                .svcs
                .iter()
                .find(|s| s.name == names[0])
                .map(|s| s.image_ref.clone())
                .unwrap_or_default();
            let line = format!("{} run one image, {image_ref}.", and_words(names));
            // wrapped at 94 columns, as the other comments of the file
            let mut cur = String::new();
            for w in line.split(' ') {
                if !cur.is_empty() && cur.len() + 1 + w.len() > 94 {
                    text.push_str(&cur);
                    text.push('\n');
                    cur.clear();
                }
                if !cur.is_empty() {
                    cur.push(' ');
                }
                cur.push_str(w);
            }
            text.push_str(&cur);
            text.push('\n');
        }
        text.push_str(
            "They share one unpacked copy of their image in the root, each service with its own\n\
             /tmp and mounts. false gives each service a copy of its own, and on the Mac the root\n\
             lives in the guest's RAM (MANIFEST.md, \"root\").",
        );
        format!("{}  share_images: true\n", comment(&text, 2))
    }

    /// The images directory, relative to the output's folder (`--images-dir`, else `images`).
    /// `--upgrade-to` (Milestone 392): the image `vref` as another version of `svc`, resolved by
    /// digest as an image of the Compose file is, and pinned in the lock file.
    fn version_of(&mut self, wh: &str, svc: &Svc, vref: &str) -> R<SvcVersion> {
        if svc.build.is_some() || svc.from_docker {
            return err(format!(
                "{wh}: --upgrade-to names a service whose image is built locally or saved from \
                 Docker; give it a published image"
            ));
        }
        let info = self.image_info(vref, false)?;
        let (reg, repo, tag, digest) = parse_ref(vref);
        let Some(name) = tag.clone().filter(|t| hydo_schedule::version_name_ok(t)) else {
            return err(format!(
                "{wh}: --upgrade-to {vref}: the image's tag names the version (U=<service>@<step>:<tag>), \
                 so give a tag such as 2.8.0"
            ));
        };
        let base = svc.image_ref.rsplit_once(':').map(|x| x.1.to_string());
        if base.as_deref() == Some(name.as_str()) || svc.versions.iter().any(|v| v.name == name) {
            return err(format!(
                "{wh}: --upgrade-to {vref}: the version {name} is named twice"
            ));
        }
        let stem = file_stem(&reg, &repo, tag.as_deref(), digest.as_deref())?;
        let idir = self.images_dir();
        let x86 = format!("{idir}/{stem}-amd64.docker.tar");
        let arm = format!("{idir}/{stem}-arm64-oci");
        let plat = info.getn("platforms").clone();
        let unresolved = info.getn("unresolved").truthy();
        let image = if plat.has("arm64") || unresolved {
            Img::Two(x86, arm)
        } else {
            Img::One(x86)
        };
        let iname = pstr(info.getn("name"));
        Ok(SvcVersion {
            name: name.clone(),
            image,
            image_ref: format!("{iname}:{name}"),
            info,
        })
    }

    fn images_dir(&self) -> String {
        self.o
            .images_dir
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "images".into())
    }

    /// The two image files of `r` (x86_64, arm64), relative to the output's folder.
    fn image_files(&self, r: &str) -> R<(String, String)> {
        let (reg, repo, tag, digest) = parse_ref(r);
        let stem = file_stem(&reg, &repo, tag.as_deref(), digest.as_deref())?;
        let idir = self.images_dir();
        Ok((
            format!("{idir}/{stem}-amd64.docker.tar"),
            format!("{idir}/{stem}-arm64-oci"),
        ))
    }

    /// The image of `r` is a local build already: an image file of either architecture is there,
    /// or the lock pins it as a local build.
    fn local_known(&self, r: &str) -> R<bool> {
        if self
            .lock
            .get(r)
            .is_some_and(|e| e.getn("local_build").truthy())
        {
            return Ok(true);
        }
        let (x86, arm) = self.image_files(r)?;
        Ok(exists(&join(&self.odir, &x86)) || exists(&join(&self.odir, &arm)))
    }

    /// The image of a service built locally (M214). When neither this machine's file nor a pin
    /// for its architecture is there, it is built now (unless --no-build, or no Docker CLI
    /// answers: the second value then says why it is not pinned). The files there are read for
    /// their digest and settings, and the lock records them as the pin (a file whose digest
    /// differs from the lock's pin re-pins it, with a warning). The platforms of the result are
    /// empty when nothing is pinned.
    fn local_build_info(
        &mut self,
        r: &str,
        args: &[String],
        tag: &str,
        wh: &str,
    ) -> R<(Y, String)> {
        let (x86, arm) = self.image_files(r)?;
        let pin = self
            .lock
            .get(r)
            .filter(|e| e.getn("local_build").truthy())
            .cloned();
        let host = localbuild::host_arch();
        let pk = localbuild::plat_key(host);
        let host_file = if host == "x86_64" { &x86 } else { &arm };
        let pinned_here = pin.as_ref().is_some_and(|p| p.getn("platforms").has(pk));
        let mut why = String::new();
        if !exists(&join(&self.odir, host_file)) && !pinned_here {
            if self.o.no_build {
                why = "--no-build".into();
            } else {
                let d = self
                    .docker
                    .get_or_insert_with(|| localbuild::find_docker(self.o.docker.as_deref()))
                    .clone();
                match d {
                    localbuild::Docker::Found(d) => {
                        std::fs::create_dir_all(&self.odir)
                            .map_err(|e| ComposeError::os(e, &self.odir))?;
                        let built = localbuild::build(
                            "hydo-compose",
                            &d,
                            &self.odir,
                            host,
                            tag,
                            args,
                            host_file,
                        )
                        .and_then(|(part, _)| {
                            localbuild::place(&part, &join(&self.odir, host_file))
                        });
                        if let Err(e) = built {
                            why = format!("the build failed: {e}");
                        }
                    }
                    other => why = localbuild::docker_hint(&other),
                }
            }
        }
        let mut plats = pin
            .as_ref()
            .and_then(|p| p.get("platforms"))
            .filter(|p| p.is_map())
            .cloned()
            .unwrap_or(Y::Map(Vec::new()));
        for (a, f) in [("amd64", &x86), ("arm64", &arm)] {
            let path = join(&self.odir, f);
            if !exists(&path) {
                continue;
            }
            let p = ocilocal::config_from_file(&path, a)?;
            if let Some(old) = plats.get(a) {
                if old.getn("digest") != p.getn("digest") {
                    self.w.warn(
                        "build",
                        format!(
                            "{wh}: the file {f} is {}, but {} pinned {}: re-pinned to the file",
                            pstr(p.getn("digest")),
                            hydo_manifest::py::basename(&self.lock_path),
                            pstr(old.getn("digest"))
                        ),
                    );
                }
            }
            plats.set(Y::s(a), p);
        }
        let mut info = local_entry(r)?;
        info.set(Y::s("platforms"), plats.clone());
        if plats.truthy() && self.lock.get(r) != Some(&info) {
            self.lock.set(Y::s(r), info.clone());
            self.lock_dirty = true;
        }
        Ok((info, why))
    }

    /// Docker Compose's project name (`name:`, else the Compose file's directory), as it names
    /// the image of a `build:` without `image:` (`<project>-<service>`).
    fn compose_project(&self) -> String {
        let raw = match (&self.o.name, self.doc.get("name")) {
            (Some(n), _) if !n.is_empty() => n.clone(),
            (_, Some(n)) if n.truthy() => pstr(n),
            _ => hydo_manifest::py::basename(&self.cdir),
        };
        let p: String = raw
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let p = p.trim_matches('-').to_string();
        if p.is_empty() {
            "compose".into()
        } else {
            p
        }
    }

    /// The lock entry of a registry image `r`: from the lock, from an image file of the images
    /// directory, or resolved from the registry. `docker_ok`: with `--from-docker`, an image the
    /// registry does not give is saved from the local Docker ([`Self::docker_info`]).
    fn image_info(&mut self, r: &str, docker_ok: bool) -> R<Y> {
        if let Some(i) = self.lock.get(r) {
            if i.getn("from_docker").truthy() {
                return self.docker_info(r);
            }
            return Ok(i.clone());
        }
        let (reg, repo, tag, digest) = parse_ref(r);
        let stem = file_stem(&reg, &repo, tag.as_deref(), digest.as_deref())?;
        let idir = join(
            &self.odir,
            self.o
                .images_dir
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("images"),
        );
        let amd = join(&idir, &format!("{stem}-amd64.docker.tar"));
        let base = |plats: Y| {
            Y::Map(vec![
                (Y::s("ref"), Y::s(r)),
                (Y::s("name"), Y::Str(short_name(&reg, &repo))),
                (Y::s("tag"), opt_y(tag.clone())),
                (Y::s("index_digest"), opt_y(digest.clone())),
                (Y::s("registry"), Y::s(&reg)),
                (Y::s("repo"), Y::s(&repo)),
                (Y::s("platforms"), plats),
            ])
        };
        if exists(&amd) {
            let mut plats = Y::Map(vec![(
                Y::s("amd64"),
                ocilocal::config_from_file(&amd, "amd64")?,
            )]);
            let arm = join(&idir, &format!("{stem}-arm64-oci"));
            if exists(&arm) {
                plats.set(Y::s("arm64"), ocilocal::config_from_file(&arm, "arm64")?);
            }
            let mut info = base(plats);
            info.set(Y::s("from"), Y::s("local file"));
            return Ok(info);
        }
        if self.o.no_resolve {
            let mut info = base(Y::Map(Vec::new()));
            info.set(Y::s("unresolved"), Y::Bool(true));
            return Ok(info);
        }
        eprintln!("hydo-compose: resolving {r}");
        let info = match registry::resolve_image(self.reg, r) {
            Ok(i) => i,
            Err(e) if docker_ok && self.o.from_docker => {
                eprintln!("hydo-compose: {e}");
                eprintln!("hydo-compose: {r}: saving it from the local Docker instead (--from-docker)");
                return self.docker_info(r);
            }
            Err(e) if docker_ok && !e.0.contains("--from-docker") => {
                return err(format!(
                    "{e} (an image that the local Docker has: `hydo compose --from-docker` saves it from there)"
                ))
            }
            Err(e) => return Err(e),
        };
        self.lock.set(Y::s(r), info.clone());
        self.lock_dirty = true;
        Ok(info)
    }

    /// The image `r` saved from the local Docker (`--from-docker`, Milestone 320), for a
    /// registry hydo cannot log in to. When neither this machine's file nor a pin for its
    /// architecture is there, `docker save --platform` writes the file now. The files there are
    /// read for their digest and settings, and the lock pins them (`from_docker: true`); a file
    /// whose digest differs from the pin re-pins it, with a warning. fetch-images.sh saves a
    /// missing file again and stops at a digest other than the pin.
    fn docker_info(&mut self, r: &str) -> R<Y> {
        let (x86, arm) = self.image_files(r)?;
        let pin = self
            .lock
            .get(r)
            .filter(|e| e.getn("from_docker").truthy())
            .cloned();
        let host = localbuild::host_arch();
        let pk = localbuild::plat_key(host);
        let host_file = if host == "x86_64" { &x86 } else { &arm };
        let pinned_here = pin.as_ref().is_some_and(|p| p.getn("platforms").has(pk));
        if !exists(&join(&self.odir, host_file)) && !pinned_here {
            let d = self
                .docker
                .get_or_insert_with(|| localbuild::find_docker(self.o.docker.as_deref()))
                .clone();
            let localbuild::Docker::Found(d) = d else {
                return err(format!(
                    "image {r}: --from-docker saves it from the local Docker, but {}",
                    localbuild::docker_hint(&d)
                ));
            };
            std::fs::create_dir_all(&self.odir).map_err(|e| ComposeError::os(e, &self.odir))?;
            localbuild::save("hydo-compose", &d, &self.odir, host, r, host_file)
                .and_then(|(part, _)| localbuild::place(&part, &join(&self.odir, host_file)))
                .map_err(|e| ComposeError(format!("image {r}: {e}")))?;
        }
        let mut plats = pin
            .as_ref()
            .and_then(|p| p.get("platforms"))
            .filter(|p| p.is_map())
            .cloned()
            .unwrap_or(Y::Map(Vec::new()));
        for (a, f) in [("amd64", &x86), ("arm64", &arm)] {
            let path = join(&self.odir, f);
            if !exists(&path) {
                continue;
            }
            let p = ocilocal::config_from_file(&path, a)?;
            if let Some(old) = plats.get(a) {
                if old.getn("digest") != p.getn("digest") {
                    self.w.warn(
                        "image",
                        format!(
                            "image {r}: the file {f} is {}, but {} pinned {}: re-pinned to the file",
                            pstr(p.getn("digest")),
                            hydo_manifest::py::basename(&self.lock_path),
                            pstr(old.getn("digest"))
                        ),
                    );
                }
            }
            plats.set(Y::s(a), p);
        }
        let mut info = docker_entry(r)?;
        info.set(Y::s("platforms"), plats);
        if self.lock.get(r) != Some(&info) {
            self.lock.set(Y::s(r), info.clone());
            self.lock_dirty = true;
        }
        Ok(info)
    }

    // ------------------------------------------------------------ services

    pub fn run(&mut self) -> R<String> {
        self.load()?;
        self.lock_load();
        let raw = self.doc.getn("services").clone();
        // Milestone 499 (tentative number): a Compose file whose every service is in a profile
        // (Joplin Server's `server` and `full`) starts nothing without `--profile`, and the
        // import stopped with "no service left after profiles". Without --profile, the import
        // takes the profile with the fewest services, the guide's smallest setup
        let profiles_of = |s: &Y| -> Vec<String> {
            as_list(if s.truthy() { s.get("profiles") } else { None })
                .iter()
                .map(pstr)
                .collect()
        };
        if self.o.profiles.is_empty()
            && !raw.map_items().is_empty()
            && raw
                .map_items()
                .iter()
                .all(|(_, s)| !profiles_of(s).is_empty())
        {
            let mut count: Vec<(String, usize)> = Vec::new();
            for (_, s) in raw.map_items() {
                for p in profiles_of(s) {
                    match count.iter_mut().find(|(q, _)| *q == p) {
                        Some(c) => c.1 += 1,
                        None => count.push((p, 1)),
                    }
                }
            }
            if let Some((p, n)) = count.iter().min_by_key(|(_, n)| *n).cloned() {
                self.w.warn(
                    "profiles",
                    format!(
                        "every service is in a profile, so `docker compose up` alone starts none: the import takes the profile {p}, the one with the fewest services ({n}); pass --profile to take another"
                    ),
                );
                self.o.profiles.push(p);
            }
        }
        let mut order: Vec<(Y, String)> = Vec::new();
        for (n, s) in raw.map_items() {
            let ns = pstr(n);
            let ps = as_list(if s.truthy() { s.get("profiles") } else { None });
            if !ps.is_empty() && !ps.iter().any(|p| self.o.profiles.contains(&pstr(p))) {
                self.w.warn(
                    "profiles",
                    format!(
                        "service {ns} is in profile(s) {} and was left out (as `docker compose up` does); pass --profile {} to include it",
                        ps.iter().map(pstr).collect::<Vec<_>>().join(", "),
                        pstr(&ps[0])
                    ),
                );
                continue;
            }
            // Milestone 445 (tentative number): `deploy.replicas: 0` (Windmill's indexer, "set to 1
            // to enable"): `docker compose up` starts no container of it
            if s.is_map() && s.getn("deploy").get("replicas").and_then(int_of) == Some(0) {
                self.w.warn(
                    "deploy",
                    format!(
                        "service {ns} has deploy.replicas 0, so `docker compose up` starts none of it; it was left out (set replicas to 1 in the Compose file to include it)"
                    ),
                );
                continue;
            }
            // Milestone 437 (tentative number): a service that only holds the settings that
            // other services merge (`base: &base` and `<<: *base` in Chatwoot's file), without
            // ports, a restart policy or a service that waits for it: Docker starts it once
            // with its image's own command and it ends, which would stop hydo's run
            if let Some((_, by)) = self.anchors.iter().find(|(a, _)| *a == ns) {
                let waited = raw.map_items().iter().any(|(_, o)| {
                    let d = o.getn("depends_on");
                    as_list(Some(d)).iter().any(|x| pstr(x) == ns)
                        || d.is_map() && d.iter_keys().iter().any(|k| pstr(k) == ns)
                });
                let restarts = s.get("restart").is_some_and(|r| {
                    let r = pstr(r);
                    !r.is_empty() && r != "no"
                });
                if s.is_map()
                    && !s.has("ports")
                    && !s.has("expose")
                    && !s.has("command")
                    && !s.has("healthcheck")
                    && !restarts
                    && !waited
                {
                    self.w.warn(
                        "services",
                        format!(
                            "service {ns} only holds the settings that {} merge (a YAML anchor), and has no ports, command, restart policy or service that waits for it: Docker starts it once with its image's own command and it ends, so it was left out",
                            and_words(by)
                        ),
                    );
                    continue;
                }
            }
            order.push((n.clone(), ns));
        }
        if order.is_empty() {
            return err("no service left after profiles");
        }
        // Several services, each with its own named volume on /data (the nodes of a cluster):
        // each gets that volume as its /data, instead of all sharing the data disk's root.
        // The same when one service has its volume on /data and another service keeps its own
        // named volume on the data disk: the data disk's root holds that other service's data, and
        // an image that takes over its /data (Redis's entrypoint chowns everything under its
        // working directory /data to its own user) would take it over too.
        let mut on_data: Vec<String> = Vec::new();
        let mut elsewhere = false;
        for (n, s) in raw.map_items() {
            if !order.iter().any(|(o, _)| o == n) || !s.is_map() {
                continue;
            }
            for v in as_list(s.get("volumes")) {
                if let Some(k) = named_volume_on_data(&v) {
                    if !on_data.contains(&k) {
                        on_data.push(k);
                    }
                } else if named_volume(&v).is_some() {
                    elsewhere = true;
                }
            }
        }
        self.own_data = on_data.len() > 1 || (!on_data.is_empty() && elsewhere);
        // any volume of any service lives on the data disk (named volumes, and bind mounts of
        // folders), so an image's own VOLUME /data must not be the data disk's root then
        self.data_used = raw.map_items().iter().any(|(n, s)| {
            order.iter().any(|(o, _)| o == n) && s.is_map() && !as_list(s.get("volumes")).is_empty()
        });
        self.own_data_why = if on_data.len() > 1 {
            "several services have their own volume on /data"
        } else {
            "the data disk also holds another service's volume"
        };
        for (n, ns) in &order {
            if let Y::Str(_) = n {
            } else {
                return err(format!(
                    "service name {} is not a string; quote it in the Compose file",
                    repr(n)
                ));
            }
            let hn = svc_name(ns);
            if let Some((other, _)) = self.names.iter().find(|(_, v)| *v == hn) {
                return err(format!(
                    "services {ns} and {other} map to the same hydo name {hn}; rename one"
                ));
            }
            self.names.push((ns.clone(), hn.clone()));
        }
        // Milestone 558 (tentative number): one note that lists every renamed service, in
        // hydo.yaml and in the import's output
        if let Some(n) = renamed_note(&self.names).filter(|_| self.o.origin.is_none()) {
            self.notes.push(n);
        }
        if order.len() > 250 - ADDR_BASE {
            return err("too many services for one /24");
        }
        for (i, (_, ns)) in order.iter().enumerate() {
            let a = if self.o.no_addr {
                "127.0.0.1".to_string()
            } else if self.bridge {
                format!("10.89.0.{}", ADDR_BASE + i)
            } else {
                format!("127.0.0.{}", ADDR_BASE + i)
            };
            self.addr.push((ns.clone(), a));
        }
        let mut jobs = self.find_jobs(&order, &raw);
        // Milestone 435: what Docker starts at once, in an order, and the one-shot containers
        // (a converted Kubernetes document says its own order and jobs)
        if self.o.origin.is_none() {
            let names: Vec<String> = order.iter().map(|(_, n)| n.clone()).collect();
            self.start = start::plan(&names, &raw, &jobs);
            jobs.extend(self.start.once.iter().map(|o| o.job.clone()));
        }
        // Milestone 407: what each service says of the others' ports, before any is imported
        for (_, ns) in &order {
            let s = raw.get(ns).cloned().unwrap_or(Y::Null);
            if !s.is_map() {
                continue;
            }
            self.peers.push(ports::Peer {
                compose: ns.clone(),
                names: ports::names_of(ns, &s),
                image: pstr(s.getn("image")),
                first_port: ports::first_port(&s),
                runs: ports::runs(&s),
                words: ports::words_of(ns, &s, &self.cdir),
            });
        }
        for (n, ns) in &order {
            let s = raw.get(ns).cloned().unwrap_or(Y::Null);
            let s = if s.truthy() { s } else { Y::Map(Vec::new()) };
            if !s.is_map() {
                return err(format!("service {ns}: must be a mapping, not {}", repr(&s)));
            }
            let _ = n;
            let svc = self.service(ns, &s, &jobs)?;
            self.svcs.push(svc);
        }
        self.warn_one_expose();
        let vt = self.doc.getn("volumes").clone();
        for (v, d) in vt.map_items() {
            if d.is_map() && d.getn("external").truthy() {
                self.w.warn(
                    "volumes",
                    format!(
                        "volume {} is external: it starts empty in the guest (no data is imported)",
                        pstr(v)
                    ),
                );
            }
            if d.is_map() {
                let drv = d.getn("driver");
                if !drv.is_none() && *drv != Y::s("local") {
                    self.w.warn(
                        "volumes",
                        format!(
                            "volume {}: driver {} ignored; it is a directory on the data disk",
                            pstr(v),
                            pstr(drv)
                        ),
                    );
                }
            }
        }
        let nets = self.doc.getn("networks").clone();
        let nets = if nets.truthy() {
            nets
        } else {
            Y::Map(Vec::new())
        };
        let custom: Vec<String> = nets
            .iter_keys()
            .iter()
            .filter(|k| **k != Y::s("default"))
            .map(pstr)
            .collect();
        if !custom.is_empty() {
            self.w.warn(
                "networks",
                format!(
                    "networks {}: all services share one {} network in the guest, so the isolation between Compose networks is not modelled (every service can reach every other)",
                    custom.join(", "),
                    if self.bridge { "bridge" } else { "loopback" }
                ),
            );
        }
        if !self.bridge {
            self.port_collisions();
        }
        // Milestone 392: every --upgrade-to names an imported service
        for (t, r) in &self.o.upgrade_to {
            if !self.svcs.iter().any(|s| s.name == *t || s.compose == *t) {
                return err(format!(
                    "--upgrade-to {t}={r}: no service {t} with an image in the Compose file"
                ));
            }
        }
        Ok(self.emit())
    }

    fn find_jobs(&self, order: &[(Y, String)], raw: &Y) -> Vec<String> {
        let mut jobs = Vec::new();
        if self.o.origin.is_some() {
            for (_, ns) in order {
                if raw.getn(ns).getn("x-hydo-job").truthy() {
                    jobs.push(ns.clone());
                }
            }
        }
        for (_, ns) in order {
            let dep = raw.getn(ns).getn("depends_on");
            for (d, c) in dep.map_items() {
                if c.is_map() && *c.getn("condition") == Y::s("service_completed_successfully") {
                    let ds = pstr(d);
                    if !jobs.contains(&ds) {
                        jobs.push(ds);
                    }
                }
            }
        }
        jobs
    }

    fn name_of(&self, n: &str) -> Option<&String> {
        lookup(&self.names, n)
    }

    /// Milestone 558 (tentative number): the service `n` in a message ([`shown_name`]); a pod of
    /// `hydo k8s` names its Kubernetes name in the brackets.
    fn shown(&self, n: &str) -> String {
        let h = self.name_of(n).map(String::as_str).unwrap_or("");
        match &self.o.origin {
            // a converted document (hydo k8s): the name is the pod's, not a Compose service's
            Some(_) if !h.is_empty() && h != n => format!("{h} (Kubernetes: {n})"),
            _ => shown_name(h, n),
        }
    }

    fn addr_of(&self, n: &str) -> String {
        lookup(&self.addr, n).cloned().unwrap_or_default()
    }

    fn service(&mut self, n: &str, s: &Y, jobs: &[String]) -> R<Svc> {
        let hn = self.name_of(n).cloned().unwrap_or_default();
        // Milestone 558 (tentative number): every message names the service by its hydo name,
        // which faults and hydo's output use, with its Compose name when they differ
        let wh = format!("service {}", self.shown(n));
        let mut comments: Vec<String> = Vec::new();
        for k in s.iter_keys() {
            let ks = pstr(&k);
            if HANDLED.contains(&ks.as_str())
                || IGNORED.contains(&ks.as_str())
                || ks.starts_with("x-")
            {
                continue;
            }
            if ks == "network_mode" && s.get("network_mode").map(pstr).as_deref() == Some("host") {
                // Docker's host network: every service sees every other on one localhost, so
                // the program's own arguments often name peers as 0.0.0.0:<port> or
                // localhost:<port>, which point at the service itself inside its own namespace.
                let how = if self.bridge {
                    "here each service has its own network namespace and addr:, so a peer named as 0.0.0.0:<port> or localhost:<port> in a command or configuration must become that peer's addr: (or import again with --network loopback: one shared loopback network)"
                } else {
                    "with --network loopback every service shares one loopback network, as with Docker's host network"
                };
                self.w.warn(&ks, format!("{wh}: network_mode: host: {how}"));
            } else if let Some((_, why)) = UNSUPPORTED.iter().find(|(u, _)| *u == ks) {
                self.w.warn(&ks, format!("{wh}: {ks}: {why}"));
            } else {
                self.w.warn(
                    &ks,
                    format!("{wh}: {ks}: not understood by hydo-compose; ignored"),
                );
            }
        }
        // A service built locally (`build:`): its image is a file that Docker builds, never a
        // pull of the tag, which usually names only the local build. A lock entry of the
        // registry pins a published image the Compose file also builds, by digest as before; a
        // tag the registry has, when nothing local is there yet, too. Otherwise the service is a
        // local build (M214): hydo compose builds its file now when it can, the lock pins the
        // file's digest, and fetch-images.sh builds it again where it is missing.
        let mut local_build: Option<Vec<String>> = None;
        let rf = if s.has("build") {
            let (bargs, skipped) = self.build_args(s.getn("build"));
            for k in skipped {
                self.w.warn(
                    "build",
                    format!("{wh}: build.{k}: not passed to docker build; ignored"),
                );
            }
            match s.get("image") {
                Some(img) => {
                    let rf = pstr(img);
                    let published = self.lock.get(&rf).is_some_and(|e| {
                        !e.getn("local_build").truthy() && !e.getn("from_docker").truthy()
                    });
                    if !published {
                        local_build = Some(bargs);
                    }
                    rf
                }
                None => {
                    // Docker Compose names the image of a build without image: <project>-<service>
                    local_build = Some(bargs);
                    format!(
                        "{}-{}",
                        self.compose_project(),
                        safe_dash(&n.to_lowercase())
                    )
                }
            }
        } else {
            let Some(img) = s.get("image") else {
                return err(format!("{wh}: no image:"));
            };
            pstr(img)
        };
        let (reg, repo, tag, digest) = parse_ref(&rf);
        let tag_ref = match &tag {
            Some(t) if !t.is_empty() => format!("{}:{t}", short_name(&reg, &repo)),
            _ => short_name(&reg, &repo),
        };
        let mut why_unpinned = String::new();
        let info = match local_build.clone() {
            Some(b) => {
                let published = if !self.o.no_resolve
                    && s.get("image").is_some()
                    && !self.local_known(&rf)?
                {
                    // a tag the registry may have; a refusal (401, 404) leaves it a local build
                    match self.image_info(&rf, false) {
                        Ok(i) => Some(i),
                        Err(e) => {
                            self.w.warn(
                                "build",
                                format!("{wh}: image {rf} is not in its registry ({e}): imported as a local build"),
                            );
                            None
                        }
                    }
                } else {
                    None
                };
                match published {
                    Some(i) => {
                        local_build = None;
                        i
                    }
                    None => {
                        let (i, why) = self.local_build_info(&rf, &b, &tag_ref, &wh)?;
                        why_unpinned = why;
                        i
                    }
                }
            }
            None => self.image_info(&rf, true)?,
        };
        let from_docker = local_build.is_none() && info.getn("from_docker").truthy();
        if s.has("build") && local_build.is_none() && pstr(info.getn("from")) != "local file" {
            self.w.warn("build", format!("{wh}: build: ignored, the image {rf} is used (build and push it, or `docker save` your local build and point image: at the file)"));
        }
        let stem = file_stem(&reg, &repo, tag.as_deref(), digest.as_deref())?;
        let idir = self.images_dir();
        let plat = info.getn("platforms").clone();
        if let Some(p) = s.get("platform").filter(|p| p.truthy()) {
            let ps = pstr(p);
            let second = ps.split('/').nth(1);
            if !matches!(second, Some("amd64") | Some("arm64")) {
                self.w.warn("platform", format!("{wh}: platform {ps}: hydo runs linux/amd64 (x86_64) and linux/arm64 (Mac) only"));
            }
        }
        let x86 = format!("{idir}/{stem}-amd64.docker.tar");
        let unresolved = info.getn("unresolved").truthy() || local_build.is_some();
        let arm = format!("{idir}/{stem}-arm64-oci");
        let fetch = self.out_dir_file("fetch-images.sh");
        if let Some(b) = &local_build {
            let lockname = hydo_manifest::py::basename(&self.lock_path);
            if plat.truthy() {
                comments.push(format!(
                    "image {tag_ref}: built locally (build:) with docker build {}; pinned by its content in {lockname}",
                    localbuild::quoted(b)
                ));
            } else {
                comments.push(format!("image {tag_ref}: built locally (build:), NOT pinned yet: sh {fetch} builds it; then run hydo compose again, so that this file takes the image's settings"));
            }
            for a in ["amd64", "arm64"] {
                if let Some(p) = plat.get(a) {
                    comments.push(format!("  linux/{a}: {}", pstr(p.getn("digest"))));
                }
            }
            if !why_unpinned.is_empty() {
                // the same text on every machine: fetch-images.sh names the architecture
                let how = format!(
                    "sh {fetch} builds it with Docker (docker build {}, then docker save; without Docker it prints both commands); then run hydo compose again, so that hydo.yaml takes the image's settings (its HEALTHCHECK, EXPOSE and VOLUME)",
                    localbuild::quoted(b)
                );
                let text = if why_unpinned == "--no-build" {
                    format!("{wh}: image {tag_ref} is built locally (build:) and not built now (--no-build): {how}")
                } else {
                    format!("{wh}: image {tag_ref} is built locally (build:) and is not pinned, because {why_unpinned}. Then {how}")
                };
                self.w.warn("build", text);
            }
        }
        let image = if plat.has("arm64") || unresolved || from_docker {
            Img::Two(x86, arm)
        } else {
            Img::One(x86)
        };
        let iname = pstr(info.getn("name"));
        let image_ref = match &tag {
            Some(t) if !t.is_empty() => format!("{iname}:{t}"),
            _ => iname.clone(),
        };
        if local_build.is_some() {
        } else if from_docker {
            comments.push(format!(
                "image {rf}: saved from the local Docker (--from-docker), pinned by its content in {}; sh {fetch} saves it again where the file is missing",
                hydo_manifest::py::basename(&self.lock_path)
            ));
            // Milestone 521: an image built by hand from a Dockerfile of the folder; another
            // machine's fetch-images.sh can only save it from that machine's Docker
            let mut files = localbuild::dockerfiles_in(std::path::Path::new(&self.odir));
            if self.cdir != self.odir {
                for f in localbuild::dockerfiles_in(std::path::Path::new(&self.cdir)) {
                    let f = relpath(&join(&self.cdir, &f), &self.odir);
                    if !files.contains(&f) {
                        files.push(f);
                    }
                }
            }
            if !files.is_empty() {
                self.w.warn(
                    "image",
                    format!(
                        "{wh}: image {rf} is saved from this machine's Docker (--from-docker), and the folder has {} {}: if it built {rf}, give the service `build:` (context: and dockerfile:) next to `image: {rf}` in the Compose file and run hydo compose again, so that fetch-images.sh builds the image on a machine whose Docker does not hold it; otherwise fetch-images.sh stops there",
                        if files.len() == 1 { "the Dockerfile" } else { "the Dockerfiles" },
                        files.join(", ")
                    ),
                );
            }
            for a in ["amd64", "arm64"] {
                if let Some(p) = plat.get(a) {
                    comments.push(format!("  linux/{a}: {}", pstr(p.getn("digest"))));
                }
            }
        } else if unresolved {
            comments.push(format!("image {rf}: NOT resolved to a digest (--no-resolve); fetch-images.sh fetches the tag, which can change"));
            self.w.warn(
                "image",
                format!("{wh}: image {rf} is not pinned by digest (--no-resolve)"),
            );
        } else {
            comments.push(format!(
                "image {rf} = {}/{}@{}",
                pstr(info.getn("registry")),
                pstr(info.getn("repo")),
                pstr(info.getn("index_digest"))
            ));
            for a in ["amd64", "arm64"] {
                if let Some(p) = plat.get(a) {
                    let var = pstr(p.getn("variant"));
                    let var = if p.getn("variant").truthy() {
                        format!("/{var}")
                    } else {
                        String::new()
                    };
                    comments.push(format!("  linux/{a}{var}: {}", pstr(p.getn("digest"))));
                }
            }
        }
        // a local build made on a Mac has only its arm64 file: its settings come from there
        let mut info = info;
        if (local_build.is_some() || from_docker) && !plat.has("amd64") && plat.has("arm64") {
            let mut p = plat.clone();
            p.set(Y::s("amd64"), plat.getn("arm64").clone());
            info.set(Y::s("platforms"), p);
        }
        let plat = info.getn("platforms").clone();
        let am = settings_platform(&plat);
        if local_build.is_none()
            && !from_docker
            && !unresolved
            && !plat.has("amd64")
            && plat.has("arm64")
        {
            self.w.warn(
                "image",
                format!("{wh}: image {rf} has only a linux/arm64 build: it runs on the Mac engine only, and fetch-images.sh stops on an x86_64 machine"),
            );
        }
        let cfg = am
            .get("config")
            .filter(|x| x.truthy())
            .cloned()
            .unwrap_or(Y::Map(vec![]));
        let av = am.getn("variant");
        if *av == Y::s("v3") || *av == Y::s("v4") {
            self.cpu = Some("v3".into());
            comments.push(format!(
                "linux/amd64 variant {}: needs AVX2 (guest.cpu: v3)",
                pstr(av)
            ));
            if *av == Y::s("v4") {
                self.w.warn(
                    "cpu",
                    format!(
                        "{wh}: the image is built for x86-64-v4 (AVX-512); hydo offers v3 at most"
                    ),
                );
            }
        }
        let base = repo.rsplit('/').next().unwrap_or("").to_string();
        let fam = FAMILIES.iter().find(|f| re(f.0).is_match(&base));
        if let Some(f) = fam {
            if f.3 == Some("v3") {
                self.cpu = Some("v3".into());
                comments.push(format!("{base} is known to need AVX2 (guest.cpu: v3)"));
            }
        }
        // Milestone 435: MongoDB 5.0 and later are built for AVX on x86_64, and mongod stops
        // with SIGILL on the default x86-64-v2 (Rocket.Chat's MongoDB 8.2 under --auto)
        if !comments.iter().any(|c| c.contains("guest.cpu: v3")) {
            if let Some(v) = mongo_avx(&base, tag.as_deref()) {
                self.cpu = Some("v3".into());
                comments.push(format!("MongoDB {v} needs AVX (guest.cpu: v3): MongoDB 5.0 and later stop with SIGILL (illegal instruction) on the default x86-64-v2"));
            }
        }
        let ent = words(s.get("entrypoint"), &format!("{wh} entrypoint"))?;
        let cmd = words(s.get("command"), &format!("{wh} command"))?;
        let mut svc = Svc {
            name: hn.clone(),
            compose: n.to_string(),
            comments,
            info: info.clone(),
            image,
            image_ref,
            entrypoint: ent.clone(),
            cmd: cmd.clone(),
            job: None,
            env: Vec::new(),
            workdir: None,
            user: None,
            port: None,
            listen: Vec::new(),
            addr: String::new(),
            noaddr: false,
            depends_on: Vec::new(),
            start_started: false,
            start_why: String::new(),
            start_peer: false,
            setup: None,
            ready: String::new(),
            ready_timeout: None,
            recovery_false: false,
            restart: None,
            mounts: Vec::new(),
            origin: Vec::new(),
            env_file: None,
            setup_pre: None,
            log_user: false,
            owner_name: None,
            job_kind: None,
            once: None,
            build: local_build.clone(),
            from_docker,
            keeps_data: false,
            port_expose: false,
            versions: Vec::new(),
            ulimits: Vec::new(),
            sysctls: Vec::new(),
            pid_namespace: false,
            pid_systemctl: None,
            hostname: None,
        };
        // Milestone 392: the images of the service's other versions
        for (target, vref) in self.o.upgrade_to.clone() {
            if target == *n || target == hn {
                let v = self.version_of(&wh, &svc, &vref)?;
                svc.versions.push(v);
            }
        }
        if self.o.origin.is_some() {
            // the x-hydo-* keys of a converted document (M243)
            let strs = |k: &str| as_list(s.get(k)).iter().map(pstr).collect::<Vec<_>>();
            svc.origin = strs("x-hydo-origin");
            svc.comments.extend(strs("x-hydo-comments"));
            let one = |k: &str| s.get(k).filter(|v| v.truthy()).map(pstr);
            svc.env_file = one("x-hydo-env-file");
            svc.setup_pre = one("x-hydo-setup");
            svc.job_kind = one("x-hydo-job");
        }
        if let Some(o) = self.start.once_of(n) {
            svc.once = Some(format!(
                "a one-shot container ({}): Docker runs it once and never again after it ended with 0, also not after a reboot. It idles here, its command runs {}, and a mark on the data disk keeps a recovery boot from running it again (Milestone 435). job: true keeps the explorer's faults off it",
                o.why,
                start::where_words(o, &|x| self.shown(x))
            ));
            if o.runners.is_empty() {
                svc.job_kind = Some("provision".into());
            }
        }
        let is_job = jobs.iter().any(|j| j == n);
        if is_job {
            self.job(&mut svc, &cfg, ent.as_deref(), cmd.as_deref(), &wh);
        }
        // env: env_file first, environment overrides
        let mut env: Vec<(String, String)> = Vec::new();
        let put = |env: &mut Vec<(String, String)>, k: String, v: String| {
            if let Some(e) = env.iter_mut().find(|(x, _)| *x == k) {
                e.1 = v;
            } else {
                env.push((k, v));
            }
        };
        for ef in as_list(s.get("env_file")) {
            let (path, req) = if ef.is_map() {
                (
                    ef.getn("path").clone(),
                    ef.get("required").cloned().unwrap_or(Y::Bool(true)),
                )
            } else {
                (ef.clone(), Y::Bool(true))
            };
            let Y::Str(path) = path else {
                return err(format!(
                    "{wh}: env_file path {} is not a string",
                    repr(&path)
                ));
            };
            let mut p = if isabs(&path) {
                path.clone()
            } else {
                join(&self.cdir, &path)
            };
            // Milestone 437 (tentative number): a missing env_file whose example is beside it
            // (Chatwoot's `.env` and `.env.example`): the guide copies the example
            if !Path::new(&p).is_file() {
                if let Some(ex) = example_beside(&p)
                    .or_else(|| example_by_compose(&p, &self.cpath))
                    .or_else(|| example_elsewhere(&p, &self.cdir))
                {
                    self.w.warn(
                        "env_file",
                        format!(
                            "{wh}: env_file {path} does not exist: its values come from {}, which the project's guide copies to {path}; check them (passwords, secrets) in hydo/hydo.yaml",
                            relpath(&ex, &self.cdir)
                        ),
                    );
                    p = ex;
                }
            }
            let docs_made = self
                .docs_env
                .as_ref()
                .filter(|(d, _)| {
                    !Path::new(&p).is_file()
                        && hydo_manifest::py::normpath(d) == hydo_manifest::py::normpath(&p)
                })
                .map(|(_, e)| e.clone());
            let (e, bare) = match docs_made {
                Some(e) => {
                    self.w.warn(
                        "env_file",
                        format!("{wh}: env_file {path} does not exist: its values are the variables that the project's guide has a person write into it, with test values"),
                    );
                    (
                        e.into_iter().map(|(k, v)| (k, v, false)).collect(),
                        Vec::new(),
                    )
                }
                None => parse_env_file(&p, req.truthy())?,
            };
            // Milestone 499 (tentative number): Compose interpolates an env file's values, from
            // the file's own lines above and the project's variables (Ghostfolio's example has
            // `DATABASE_URL=postgresql://${POSTGRES_USER}:${POSTGRES_PASSWORD}@postgres:5432/...`);
            // before, the service got the text `${POSTGRES_USER}` and its database refused it
            let mut seen_here: Vec<(String, String)> = Vec::new();
            // Milestone 535 (tentative number): not a value in single quotes, which Compose takes
            // as written; a value with `$$` has its other variables replaced too
            for (k, v, literal) in e {
                let v = if !literal && v.contains('$') {
                    let saved = self.interp.env.clone();
                    for (a, b) in &seen_here {
                        if !self.interp.env.iter().any(|(x, _)| x == a) {
                            self.interp.env.push((a.clone(), b.clone()));
                        }
                    }
                    let r =
                        self.interp
                            .sub(&v, &format!("{wh}: env_file {path}: {k}"), &mut self.w);
                    self.interp.env = saved;
                    r.unwrap_or(v)
                } else {
                    v
                };
                seen_here.push((k.clone(), v.clone()));
                put(&mut env, k, unesc(&v));
            }
            for k in bare {
                self.w.warn(
                    "env_file",
                    format!("{wh}: {k} in {path} has no value; left out"),
                );
            }
        }
        for (k, v) in self.env_of(s.get("environment"), &wh)? {
            put(&mut env, k, unesc(&v));
        }
        // Milestone 503 (tentative number): the first administrator that the Compose file
        // leaves in comments for a person to turn on (Planka's `# - DEFAULT_ADMIN_EMAIL=...` and
        // `# - DEFAULT_ADMIN_PASSWORD=...`): the app makes it at its first start, and hydo-drive
        // signs in as it; it gets hydo's test account
        // (not for a store of the first families: PostgreSQL, MySQL, Redis, MongoDB)
        let short = pstr(s.getn("image"));
        let short = short.split(['@', ':']).next().unwrap_or("");
        let short = short.rsplit('/').next().unwrap_or("");
        let store = FAMILIES[..4].iter().any(|f| re(f.0).is_match(short));
        let commented = self
            .interp
            .docs
            .first()
            .filter(|_| !store)
            .map(|t| commented_account(t, n))
            .unwrap_or_default();
        let mut added = Vec::new();
        for (k, v) in commented {
            if env.iter().any(|(x, _)| *x == k) {
                continue;
            }
            put(&mut env, k.clone(), v);
            added.push(k);
        }
        if !added.is_empty() {
            svc.comments.push(format!(
                "env {}: the Compose file's commented first administrator, turned on with hydo's test account (hydo compose)",
                added.join(", ")
            ));
        }
        // Milestone 479 (tentative number): a secret of the application that the Compose file or
        // its example `.env` leaves as a placeholder (Docmost's `APP_SECRET:
        // 'REPLACE_WITH_LONG_SECRET'`, which its server refuses at its start) gets a test secret,
        // in the form that the documentation names, as an unset one does since Milestone 437
        for (k, v) in env.iter_mut() {
            // Milestone 499 (tentative number): an empty secret that the documentation calls
            // required or has a person generate (Snipe-IT's `APP_KEY=` under "REQUIRED. Generate
            // an APP_KEY with ... artisan key:generate"), whose program refuses to start without it
            let empty = v.is_empty()
                && interp::own_secret_name(k)
                && (interp::secret_name(k) || interp::required_by_docs(k, &self.interp.docs));
            if !(empty || (interp::own_secret_name(k) && interp::placeholder(v))) {
                continue;
            }
            let (t, how) = interp::documented_secret(k, Some(v), &self.interp.docs);
            let was = if empty {
                "empty".to_string()
            } else {
                format!("the placeholder {v:?}")
            };
            self.w.warn(
                "environment",
                format!(
                    "{wh}: {k} is {was}, which the guide has a person replace; it became the test secret {t}{how}"
                ),
            );
            svc.comments.push(if empty {
                format!("env {k}: the Compose file's empty value became a test secret{how} (hydo compose)")
            } else {
                format!("env {k}: the Compose file's placeholder {v:?} became a test secret{how} (hydo compose)")
            });
            *v = t;
        }
        // Milestone 445 (tentative number): a command that installs packages at each start
        // (Firefly III's cron: `apk add tzdata && ...`) needs a package mirror, which the guest
        // does not reach
        let line: String = as_list(s.get("entrypoint"))
            .iter()
            .chain(as_list(s.get("command")).iter())
            .map(pstr)
            .collect::<Vec<_>>()
            .join(" ");
        for (tool, pkgs) in installs_at_start(&line) {
            self.w.warn(
                "command",
                format!(
                    "{wh}: its command installs {} with `{tool}` at each start, which needs a package mirror that hydo's guest does not reach, so the step fails; build an image that has {} or leave the step out of the command",
                    and_words(&pkgs),
                    if pkgs.len() == 1 { "it" } else { "them" }
                ),
            );
        }
        // Milestone 437 (tentative number): what a known image needs at its first start
        for (img, k, v, why) in FIRST_START {
            if base == *img && !env.iter().any(|(x, _)| x == k) {
                env.push((k.to_string(), v.to_string()));
                svc.comments
                    .push(format!("env {k}={v}: {why} (hydo compose adds it)"));
            }
        }
        let said: Vec<String> = as_list(s.get("command"))
            .iter()
            .chain(as_list(s.get("entrypoint")).iter())
            .map(pstr)
            .flat_map(|w| w.split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .collect();
        for (img, words, cmd, why) in FIRST_COMMAND {
            if base == *img
                && words.iter().all(|w| said.iter().any(|x| x == w))
                && svc.setup_pre.is_none()
            {
                let n = svc.name.clone();
                svc.setup_pre = Some(format!(
                    "[ -f /data/.hydo/first.{n}.done ] || {{ hydo-oci {n} {cmd} && mkdir -p /data/.hydo && : > /data/.hydo/first.{n}.done && sync; }}"
                ));
                svc.comments.push(format!(
                    "setup: `{cmd}` once for the data disk: {why} (hydo compose adds it)"
                ));
            }
        }
        // The official PostgreSQL image stops at its first start without a password (Chatwoot's
        // file leaves POSTGRES_PASSWORD empty for the person to fill in): a test database lets
        // every client in, as POSTGRES_HOST_AUTH_METHOD=trust does
        let pg = re(FAMILIES[0].0).is_match(&base);
        let has = |k: &str| env.iter().any(|(x, v)| x == k && !v.is_empty());
        if pg
            && !has("POSTGRES_PASSWORD")
            && !has("POSTGRES_PASSWORD_FILE")
            && !has("POSTGRES_HOST_AUTH_METHOD")
        {
            env.retain(|(x, _)| x != "POSTGRES_HOST_AUTH_METHOD");
            env.push(("POSTGRES_HOST_AUTH_METHOD".into(), "trust".into()));
            svc.comments.push("env POSTGRES_HOST_AUTH_METHOD=trust: POSTGRES_PASSWORD is empty, and the image stops at its first start without a password or this (hydo compose adds it)".into());
            self.w.warn(
                "environment",
                format!("{wh}: POSTGRES_PASSWORD is empty: POSTGRES_HOST_AUTH_METHOD=trust added, so that the image starts and lets its clients in without a password"),
            );
        }
        // Milestone 499 (tentative number): the official MySQL and MariaDB images stop at their
        // first start without a root password ("You need to specify one of
        // MARIADB_ROOT_PASSWORD, ..."), which Snipe-IT's file leaves to its `.env`: a test
        // database lets root in without one, as MYSQL_ALLOW_EMPTY_PASSWORD=yes does
        let my = re(FAMILIES[1].0).is_match(&base);
        let has = |k: &str| env.iter().any(|(x, v)| x == k && !v.is_empty());
        if my
            && ![
                "MYSQL_ROOT_PASSWORD",
                "MYSQL_ROOT_PASSWORD_FILE",
                "MYSQL_ALLOW_EMPTY_PASSWORD",
                "MYSQL_RANDOM_ROOT_PASSWORD",
                "MARIADB_ROOT_PASSWORD",
                "MARIADB_ROOT_PASSWORD_FILE",
                "MARIADB_ROOT_PASSWORD_HASH",
                "MARIADB_ALLOW_EMPTY_ROOT_PASSWORD",
                "MARIADB_RANDOM_ROOT_PASSWORD",
            ]
            .iter()
            .any(|k| has(k))
        {
            env.retain(|(x, _)| x != "MYSQL_ALLOW_EMPTY_PASSWORD");
            env.push(("MYSQL_ALLOW_EMPTY_PASSWORD".into(), "yes".into()));
            svc.comments.push("env MYSQL_ALLOW_EMPTY_PASSWORD=yes: the root password is empty, and the image stops at its first start without a password or this (hydo compose adds it)".into());
            self.w.warn(
                "environment",
                format!("{wh}: the root password is empty: MYSQL_ALLOW_EMPTY_PASSWORD=yes added, so that the image starts"),
            );
        }
        // Milestone 499 (tentative number): a program that reads every variable named `*_FILE` as
        // the path of a Docker secret (Wakapi's `loadSecretFiles`) stopped at the launcher's
        // `HYDO_BUGGIFY_FILE`, whose file exists only when BUGGIFY is on. A service whose own
        // environment uses that convention, and that is no database image (their entrypoints
        // read only their own names), gets a file that is always there
        let db_image = FAMILIES[..2].iter().any(|f| re(f.0).is_match(&base));
        if !db_image
            && env
                .iter()
                .any(|(k, _)| k.ends_with("_FILE") && k != "HYDO_BUGGIFY_FILE")
            && !env.iter().any(|(k, _)| k == "HYDO_BUGGIFY_FILE")
        {
            env.push(("HYDO_BUGGIFY_FILE".into(), "/dev/null".into()));
            svc.comments.push("env HYDO_BUGGIFY_FILE=/dev/null: the service names secrets by `*_FILE` variables, and a program that reads every such variable stops at a file that is missing; hydo's BUGGIFY file exists only when BUGGIFY is on (hydo compose adds it)".into());
        }
        svc.env = env;
        if let Some(wd) = s.get("working_dir").filter(|x| x.truthy()) {
            svc.workdir = Some(pstr(wd));
        }
        // Milestone 443 (tentative number): s6-overlay's /init runs only as process 1
        svc.pid_namespace = svc.job.is_none() && starts_s6_overlay(&cfg, ent.as_deref());
        // Milestone 558 (tentative number): and systemctl starts a daemon only for a program that
        // is process 1 of its own PID namespace
        if svc.job.is_none() && !svc.pid_namespace {
            if let Some(c) = systemctl_start_of(&cfg, ent.as_deref(), cmd.as_deref()) {
                svc.pid_namespace = true;
                self.w.warn(
                    "pid_namespace",
                    format!("{wh}: its start runs `{c}`, which hands over to systemctl, and systemctl starts nothing unless the program is process 1 of its own PID namespace (`Running in chroot, ignoring command 'start'`): pid_namespace: true added, so that it starts as process 1 there, as under Docker"),
                );
                svc.pid_systemctl = Some(c);
            }
        }
        // Milestone 428: Compose's ulimits, each limit as hydo.yaml's ulimits: takes it
        if let Some(u) = s.get("ulimits").filter(|x| x.is_map()) {
            for (k, v) in u.map_items() {
                let k = pstr(k);
                let one = |x: &Y| -> Option<serde_json::Value> {
                    match x {
                        Y::Int(n) => Some(serde_json::json!(*n as i64)),
                        Y::Str(t) => t.trim().parse::<i64>().ok().map(|n| serde_json::json!(n)),
                        _ => None,
                    }
                };
                let val = if v.is_map() {
                    let mut m = serde_json::Map::new();
                    for (pk, pv) in v.map_items() {
                        m.insert(pstr(pk), one(pv).unwrap_or(serde_json::Value::Null));
                    }
                    serde_json::Value::Object(m)
                } else {
                    one(v).unwrap_or(serde_json::Value::Null)
                };
                let mut m = serde_json::Map::new();
                m.insert(k.clone(), val);
                match hydo_manifest::ulimits::parse(&serde_json::Value::Object(m)) {
                    Ok(l) => svc.ulimits.extend(l),
                    Err(e) => self.w.warn("ulimits", format!("{wh}: {e}; left out")),
                }
            }
        } else if s.get("ulimits").is_some_and(|x| !x.is_none()) {
            self.w.warn(
                "ulimits",
                format!("{wh}: ulimits: a mapping of limits, each a number or soft: and hard:; left out"),
            );
        }
        // Milestone 512 (tentative number): Compose's sysctls, written before the services start
        if let Some(x) = s.get("sysctls").filter(|x| !x.is_none()) {
            match hydo_manifest::sysctls::parse(&y_json(x)) {
                Ok(l) => svc.sysctls = l,
                Err(e) => self.w.warn("sysctls", format!("{wh}: {e}; left out")),
            }
        }
        if let Some(u) = s.get("user").filter(|x| !x.is_none()) {
            let u = pstr(u);
            if user_placeholder(&u) {
                // Milestone 421: ntfy's file has `user: UID:GID` for the reader to fill in, and
                // `"${UID}:${GID}"` takes the values from the shell of whoever runs Compose
                let what = if u.split(':').any(|p| p.trim().is_empty()) {
                    "has an empty part, from a variable such as ${UID} that is not set here"
                } else {
                    "is a placeholder for the reader to fill in"
                };
                let note = format!(
                    "user {u:?} {what}; Docker Compose takes the user from the shell of whoever \
                     runs it, so the import left it out and the service runs as its image's user \
                     (set user: to a real uid:gid to change that)"
                );
                self.w
                    .warn(&format!("{n}.user"), format!("{}: {note}", self.shown(n)));
                svc.comments.push(note);
            } else {
                svc.user = Some(u);
            }
        }
        // ports
        let ports = self.container_ports(s, &wh);
        let mut exposed: Vec<i128> = cfg
            .getn("ExposedPorts")
            .iter_keys()
            .iter()
            .filter_map(|p| {
                let p = pstr(p);
                let h = p.split('/').next().unwrap_or("").to_string();
                (!h.is_empty() && h.chars().all(|c| c.is_ascii_digit()))
                    .then(|| h.parse().ok())
                    .flatten()
            })
            .collect();
        exposed.sort();
        if let Some(&p0) = ports.first() {
            svc.port = Some(p0);
            let mut set: Vec<i128> = ports.clone();
            set.sort();
            set.dedup();
            if set.len() > 1 {
                svc.comments.push(format!(
                    "ports {}: network faults (N=/O=) act on the first, {p0}",
                    int_list(&set)
                ));
            }
        } else if let Some(f) = self.port_named(n, s, &cfg, &exposed) {
            // Milestone 407: the port that the project names, before the first of EXPOSE
            svc.port = Some(f.port);
            svc.comments.push(format!("port {}: {}", f.port, f.why));
        } else if let Some(why) = self.worker_of(n, s, &exposed) {
            // Milestone 437 (tentative number): the image's EXPOSE belongs to its own command
            svc.comments.push(format!(
                "no port: {why}, so the image's EXPOSE {} is not its port",
                int_list(&exposed)
            ));
        } else if let Some(&e0) = exposed.first() {
            svc.port = Some(e0);
            svc.port_expose = true;
            svc.comments.push(format!(
                "port from the image's EXPOSE {}",
                int_list(&exposed)
            ));
        }
        let mut listen: Vec<i128> = ports.iter().chain(&exposed).copied().collect();
        listen.sort();
        listen.dedup();
        svc.listen = listen;
        svc.addr = self.addr_of(n);
        if self.o.no_addr {
            svc.noaddr = true;
        }
        // names
        let mut aliases: Vec<String> = vec![n.to_string()];
        for k in ["container_name", "hostname"] {
            if let Some(v) = s.get(k).filter(|x| x.truthy()) {
                aliases.push(pstr(v));
            }
        }
        // Milestone 488 (tentative number): the container's own host name, which this line of
        // /etc/hosts names at the service's address
        if self.bridge {
            let (h, why) = match s.get("hostname").filter(|x| x.truthy()) {
                Some(v) => (pstr(v), "Compose's hostname:"),
                None => (n.to_string(), "its Compose name"),
            };
            if h != svc.name {
                svc.hostname = Some((h, why));
            }
        }
        if let Some(nets) = s.get("networks").filter(|x| x.is_map()) {
            for (_, nd) in nets.map_items() {
                if nd.is_map() {
                    aliases.extend(as_list(nd.get("aliases")).iter().map(pstr));
                    // Milestone 368: an address that hydo's own order gives the service too is
                    // kept, and nothing is said (the Typesense onboarding's 10.89.0.11)
                    if let Some(ip) = nd
                        .get("ipv4_address")
                        .filter(|x| x.truthy() && pstr(x) != self.addr_of(n))
                    {
                        self.w.warn(
                            "networks",
                            format!(
                                "{wh}: ipv4_address {} ignored; the service is at {}",
                                pstr(ip),
                                self.addr_of(n)
                            ),
                        );
                    }
                }
            }
        }
        let mut uniq: Vec<String> = Vec::new();
        for a in aliases {
            if !uniq.contains(&a) {
                uniq.push(a);
            }
        }
        self.hosts.push((self.addr_of(n), uniq));
        for ln in as_list(s.get("links")) {
            let l = pstr(&ln);
            let (tgt, al) = l.split_once(':').unwrap_or((&l, ""));
            if !al.is_empty() {
                if let Some(a) = lookup(&self.addr, tgt).cloned() {
                    self.hosts.push((a, vec![al.to_string()]));
                }
            }
        }
        let eh = s.getn("extra_hosts").clone();
        let pairs: Vec<(String, Y)> = if eh.is_map() {
            eh.map_items()
                .iter()
                .map(|(h, ip)| (pstr(h), ip.clone()))
                .collect()
        } else {
            as_list(Some(&eh))
                .iter()
                .map(|x| {
                    let t = pstr(x);
                    match t.find([':', '=']) {
                        Some(i) => (t[..i].to_string(), Y::Str(t[i + 1..].to_string())),
                        None => (t.clone(), Y::s("")),
                    }
                })
                .collect()
        };
        for (h, ip) in pairs {
            let ip = if ip == Y::s("host-gateway") || ip == Y::s("") {
                if self.bridge { BRIDGE_GW } else { "127.0.0.1" }.to_string()
            } else {
                pstr(&ip)
            };
            self.hosts.push((ip, vec![h]));
        }
        // depends_on
        // Compose's meaning (M204): the short form, and the long form's condition
        // service_started, wait only until the dependency was started (start_after: started);
        // service_healthy waits until it is ready (hydo's default, start_after: ready), and so
        // does a service that names both kinds
        let dep = s.getn("depends_on").clone();
        let mut deps: Vec<String> = Vec::new();
        match &dep {
            Y::Seq(a) => {
                deps = a.iter().map(pstr).collect();
                svc.start_started = !deps.is_empty();
                if svc.start_started {
                    let ds = deps
                        .iter()
                        .map(|d| self.shown(d))
                        .collect::<Vec<_>>()
                        .join(", ");
                    svc.start_why = format!(
                        "depends_on {ds} in Compose's short form waits only until it has started"
                    );
                    svc.comments.push(format!("depends_on {ds} (short form: Compose's service_started): hydo starts it once the services before it have started, without waiting for their readiness (start_after: started)"));
                }
            }
            Y::Map(m) => {
                let cond_of = |c: &Y| {
                    if c.is_map() {
                        c.get("condition")
                            .cloned()
                            .unwrap_or(Y::s("service_started"))
                    } else {
                        Y::s("service_started")
                    }
                };
                svc.start_started =
                    !m.is_empty() && m.iter().all(|(_, c)| cond_of(c) == Y::s("service_started"));
                let mut started = Vec::new();
                let mut waits = Vec::new();
                for (d, c) in m {
                    deps.push(pstr(d));
                    let ds = self.shown(&pstr(d));
                    let cond = cond_of(c);
                    if cond == Y::s("service_started") {
                        started.push(ds.clone());
                    } else {
                        waits.push(format!("{ds} ({})", pstr(&cond)));
                    }
                    if c.is_map() {
                        if cond == Y::s("service_started") {
                            svc.comments.push(if svc.start_started {
                                format!("depends_on {ds} (service_started): hydo starts it once {ds} has started, without waiting for its readiness (start_after: started)")
                            } else {
                                format!("depends_on {ds} (service_started): hydo waits until {ds} is ready")
                            });
                        }
                        if matches!(c.get("required"), Some(Y::Bool(false))) {
                            self.w.warn("depends_on", format!("{wh}: depends_on {ds} required: false -- hydo always starts it"));
                        }
                    }
                }
                svc.start_why = if svc.start_started {
                    format!(
                        "depends_on {} with condition service_started waits only until it has started",
                        started.join(", ")
                    )
                } else {
                    format!("depends_on {} waits until it is ready", waits.join(", "))
                };
            }
            _ => {}
        }
        // Milestone 435: no depends_on in the Compose file: the services it names start first
        let named = self.start.named_of(n).to_vec();
        if deps.is_empty() && !named.is_empty() {
            let ts: Vec<String> = named.iter().map(|(t, _)| t.clone()).collect();
            // where the names are: its environment (by the keys), its command, its entrypoint
            let mut keys: Vec<String> = Vec::new();
            let mut words: Vec<String> = Vec::new();
            for (_, w) in &named {
                let into = if matches!(w.as_str(), "command" | "entrypoint" | "links") {
                    &mut words
                } else {
                    &mut keys
                };
                if !into.contains(w) {
                    into.push(w.clone());
                }
            }
            let mut wh: Vec<String> = Vec::new();
            if !keys.is_empty() {
                wh.push(format!("its environment ({})", keys.join(", ")));
            }
            wh.extend(words.iter().map(|w| format!("its {w}")));
            let tw = start::and_words(&ts);
            // Milestone 526: `its links name db`
            let plural = wh.len() > 1 || wh.iter().all(|w| w == "its links");
            let says = format!(
                "{} {}",
                start::and_words(&wh),
                if plural { "name" } else { "names" }
            );
            svc.start_why = format!("the Compose file has no depends_on, and {says} {tw}");
            svc.comments.push(format!("depends_on {}: the Compose file has no depends_on, and {says} {tw}. Docker starts every service at once and starts this one again until they answer; hydo starts them first and waits for their readiness (Milestone 435)", ts.iter().map(|x| self.name_of(x).cloned().unwrap_or_else(|| x.clone())).collect::<Vec<_>>().join(", ")));
            deps = ts;
        }
        if let Some(o) = self.start.once_of(n) {
            for t in &o.needs {
                if !deps.contains(t) {
                    deps.push(t.clone());
                }
            }
        }
        for j in self.start.runs_of(n).to_vec() {
            if !deps.contains(&j) {
                let h = self.name_of(&j).cloned().unwrap_or_else(|| j.clone());
                svc.comments.push(format!(
                    "depends_on {h}: the one-shot job {h} runs once in its setup: (Milestone 435)"
                ));
                deps.push(j);
            }
        }
        let mut deps2 = Vec::new();
        for d in deps {
            match self.name_of(&d) {
                Some(h) => deps2.push(h.clone()),
                None => {
                    if self.doc.getn("services").contains(&Y::Str(d.clone())) {
                        self.w.warn(
                            "depends_on",
                            format!("{wh}: depends on {d}, which was left out (profiles or deploy.replicas 0)"),
                        );
                        continue;
                    }
                    return err(format!("{wh}: depends_on names unknown service {d}"));
                }
            }
        }
        svc.depends_on = deps2;
        if self.o.origin.is_some() {
            if let Some(w) = s.get("x-hydo-start-after").filter(|v| v.truthy()) {
                svc.start_started = true;
                svc.start_why = pstr(w);
            }
        }
        // healthcheck -> ready
        if is_job {
            svc.ready = "true".into();
        } else {
            self.readiness(&mut svc, s, &cfg, &wh)?;
        }
        // restart (or deploy.restart_policy) -> restart: and recovery (M134)
        let (rs, from) = self.restart_of(s, &wh);
        let rs = if svc.once.is_some() { None } else { rs };
        if let Some(r) = rs {
            // where it came from, unless that is restart: with the same words
            let src = if from.starts_with("restart: ") {
                String::new()
            } else {
                format!("{from} -> ")
            };
            if r == "no" {
                svc.recovery_false = true;
                svc.comments.push(format!("{src}restart: \"no\": the service stays down when its process ends by itself, until the heal; and recovery: false (not started again after a power cut, as Docker does not restart it after a reboot; hydo still restarts it after a kill fault and at the heal)"));
            } else {
                svc.comments.push(format!("{src}restart: {r}: an agent image starts the service again when its process ends by itself while the test runs (MANIFEST.md \"Restart policies\"); hydo's kill faults keep their own restart points"));
            }
            svc.restart = Some(r);
        }
        // volumes, secrets, tmpfs, writable /run + /dev/shm
        self.mounts(&mut svc, s, &cfg, n, &wh)?;
        // Milestone 435: a one-shot job that runs in this service's setup and shares a named
        // volume with it uses the volume first, so its mount fills an empty volume from its image,
        // as Docker fills a new volume for the first container. This service's mount must not do
        // it again: a volume that is still empty would get the image folder's owner back, after
        // the job changed it (MongoDB's /data/db is 1000 in the image, and the job makes it 1001)
        let mut shared: Vec<String> = Vec::new();
        for j in self.start.runs_of(n) {
            let jv = start::volumes(self.doc.getn("services").getn(j));
            for v in start::volumes(s) {
                if jv.contains(&v) && !shared.contains(&v) {
                    shared.push(v);
                }
            }
        }
        for v in &shared {
            let src = format!("/data/vol/{}", safe_name(v));
            for m in svc.mounts.iter_mut() {
                if m.src.as_deref() == Some(src.as_str()) && m.copy_up {
                    m.copy_up = false;
                    svc.comments.push(format!("the volume {v} without copy_up: the one-shot job in its setup: fills it from the image first, as Docker fills a new volume once (Milestone 435)"));
                }
                // ... and gives it its owner (MongoDB's job makes it 1001)
                if m.src.as_deref() == Some(src.as_str()) {
                    m.owner_user = false;
                }
            }
        }
        let own: Vec<String> = svc
            .mounts
            .iter()
            .filter(|m| m.owner_user)
            .map(|m| m.dst.clone())
            .collect();
        if let (Some(name), false) = (&svc.owner_name, own.is_empty()) {
            svc.comments.push(format!(
                "owner: user: its folders on the data disk ({}) belong to the user {name} while they are empty, as a person's chown of a bind folder gives before the first start; a folder that copy_up fills keeps the image folder's owner",
                own.join(", ")
            ));
        }
        // RAM, data disk
        let deploy = s.getn("deploy").clone();
        let lim = match mem_mib(s.get("mem_limit"))? {
            Some(x) if x != 0 => Some(x),
            _ => {
                let res = deploy.getn("resources");
                let lims = res.get("limits").cloned().unwrap_or(Y::Map(vec![]));
                mem_mib(lims.get("memory"))?.filter(|x| *x != 0)
            }
        };
        let r = lim.unwrap_or(fam.map(|f| f.1).unwrap_or(DEFAULT_SVC_RAM));
        self.ram += r;
        if svc
            .mounts
            .iter()
            .any(|m| m.src.as_deref().unwrap_or("").starts_with("/data/"))
        {
            self.data_mib += fam.map(|f| f.2).unwrap_or(128);
        }
        for k in deploy.iter_keys() {
            let ks = pstr(&k);
            if ks == "resources" {
                continue;
            }
            if ks == "replicas" {
                let v = deploy.getn("replicas");
                let n = int_of(v).ok_or_else(|| {
                    ComposeError(format!("{wh}: deploy.replicas {}: not a number", pstr(v)))
                })?;
                if n > 1 {
                    self.w.warn("deploy", format!("{wh}: deploy.replicas {}: one instance is started; copy the service for more", pstr(v)));
                }
            } else if !matches!(ks.as_str(), "restart_policy" | "labels") {
                self.w.warn(
                    "deploy",
                    format!("{wh}: deploy.{ks} ignored (Swarm settings)"),
                );
            }
        }
        let resv = deploy
            .getn("resources")
            .get("reservations")
            .cloned()
            .unwrap_or(Y::Map(vec![]));
        if resv.getn("devices").truthy() {
            self.w.warn(
                "deploy",
                format!("{wh}: device reservations (GPUs) are not available"),
            );
        }
        Ok(svc)
    }

    /// environment: a list of KEY=VAL / KEY, or a mapping -> ordered (values as str).
    fn env_of(&mut self, v: Option<&Y>, wh: &str) -> R<Vec<(String, String)>> {
        let mut out: Vec<(String, String)> = Vec::new();
        let items: Vec<(String, Option<Y>)> = match v {
            None | Some(Y::Null) => return Ok(out),
            Some(Y::Map(m)) => m.iter().map(|(k, v)| (pstr(k), Some(v.clone()))).collect(),
            Some(Y::Seq(a)) => a
                .iter()
                .map(|e| {
                    let e = pstr(e);
                    match e.split_once('=') {
                        Some((k, v)) => (k.to_string(), Some(Y::s(v))),
                        None => (e, None),
                    }
                })
                .collect(),
            Some(_) => return err(format!("{wh}: environment must be a list or a mapping")),
        };
        for (k, val) in items {
            let val = match val {
                None | Some(Y::Null) => {
                    match self.interp.get(&k, &mut self.w) {
                        Some(v) => {
                            set_kv(&mut out, k, v);
                        }
                        None => self.w.warn("environment", format!("{wh}: {k} has no value and is not in .env (Compose would take it from the shell); it was left out -- give it a value in .env, or pass --use-env")),
                    }
                    continue;
                }
                Some(v) => v,
            };
            let s = match val {
                Y::Bool(b) => if b { "true" } else { "false" }.to_string(),
                other => pstr(&other),
            };
            set_kv(&mut out, k, s);
        }
        Ok(out)
    }

    /// Milestone 407: the port of a service without `ports:` that its healthcheck, the other
    /// services or its own words name ([`ports::find`]); None leaves the first of `EXPOSE`.
    fn port_named(&self, n: &str, s: &Y, cfg: &Y, exposed: &[i128]) -> Option<ports::Found> {
        let hc = s.getn("healthcheck");
        let health = if hc.is_map() && hc.getn("disable").truthy() {
            String::new()
        } else if hc.is_map() && hc.has("test") {
            ports::flat(hc.getn("test"))
        } else {
            ports::flat(cfg.getn("Healthcheck").getn("Test"))
        };
        let peer = self.peers.iter().find(|p| p.compose == n)?;
        let mut own = peer.words.clone();
        // the image's own command, where the Compose file does not replace it
        for (k, ck) in [("entrypoint", "Entrypoint"), ("command", "Cmd")] {
            if s.get(k).is_none_or(Y::is_none) && cfg.getn(ck).truthy() {
                own.push(ports::Text {
                    from: format!("the image's {ck}"),
                    text: as_list(Some(cfg.getn(ck)))
                        .iter()
                        .map(pstr)
                        .collect::<Vec<_>>()
                        .join(" "),
                });
            }
        }
        ports::find(
            n,
            &peer.names,
            exposed,
            &health,
            &own,
            &peer.image,
            &peer.runs,
            &self.peers,
        )
    }

    /// Milestone 437 (tentative number): why a service without ports of its own does not listen
    /// on its image's EXPOSE, or None. Chatwoot's sidekiq runs the image of rails with another
    /// command; it got rails's port 3000 and a readiness check that never passed.
    fn worker_of(&self, n: &str, s: &Y, exposed: &[i128]) -> Option<String> {
        if exposed.is_empty() || s.get("command").is_none_or(Y::is_none) {
            return None;
        }
        let words: String = as_list(s.get("command"))
            .iter()
            .chain(as_list(s.get("entrypoint")).iter())
            .map(pstr)
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        const WORKERS: &[&str] = &[
            "sidekiq",
            "celery",
            "worker",
            "rq",
            "resque",
            "queue",
            "jobs",
            "cron",
            "scheduler",
            "beat",
        ];
        let said = words
            .split(|c: char| !c.is_ascii_alphanumeric())
            .find(|w| WORKERS.contains(w));
        let image = pstr(s.getn("image"));
        let sibling = self
            .doc
            .getn("services")
            .map_items()
            .iter()
            .find(|(o, os)| {
                pstr(o) != n
                    && !image.is_empty()
                    && pstr(os.getn("image")) == image
                    && ports::first_port(os).is_some_and(|p| exposed.contains(&p))
            });
        match (said, sibling) {
            (_, Some((o, _))) => Some(format!(
                "it runs the image of {} with another command, and {} publishes the port",
                pstr(o),
                pstr(o)
            )),
            (Some(w), None) => Some(format!("its command is a worker's ({w})")),
            _ => None,
        }
    }

    fn container_ports(&mut self, s: &Y, wh: &str) -> Vec<i128> {
        let mut out = Vec::new();
        for p in as_list(s.get("ports")) {
            let (t, proto) = if p.is_map() {
                (
                    p.getn("target").clone(),
                    p.get("protocol").cloned().unwrap_or(Y::s("tcp")),
                )
            } else {
                let mut st = pstr(&p);
                let mut proto = "tcp".to_string();
                if let Some(i) = st.rfind('/') {
                    proto = st[i + 1..].to_string();
                    st.truncate(i);
                }
                let t = st.rsplit(':').next().unwrap_or("").to_string();
                (Y::Str(t), Y::Str(proto))
            };
            if proto != Y::s("tcp") {
                self.w.warn(
                    "ports",
                    format!(
                        "{wh}: {} port {}: network faults act on TCP/UDP to that port alike; fine",
                        pstr(&proto),
                        pstr(&t)
                    ),
                );
            }
            let ts = pstr(&t);
            let rng: Vec<&str> = ts.split('-').collect();
            match py_int(rng[0]) {
                Some(x) => out.push(x),
                None => {
                    self.w.warn(
                        "ports",
                        format!(
                            "{wh}: cannot read the container port of {}; ignored",
                            repr(&p)
                        ),
                    );
                    continue;
                }
            }
            if rng.len() > 1 {
                self.w.warn(
                    "ports",
                    format!(
                        "{wh}: port range {ts}: network faults act on the first port only ({})",
                        rng[0]
                    ),
                );
            }
        }
        for p in as_list(s.get("expose")) {
            let ps = pstr(&p);
            let h = ps.split('/').next().unwrap_or("");
            let h = h.split('-').next().unwrap_or("");
            match py_int(h) {
                Some(x) => out.push(x),
                None => self
                    .w
                    .warn("expose", format!("{wh}: cannot read {}; ignored", repr(&p))),
            }
        }
        out
    }

    /// A one-shot service other services wait for (service_completed_successfully): it idles in
    /// the guest, and its command runs in the setup of each dependent (once per boot).
    fn job(
        &mut self,
        svc: &mut Svc,
        cfg: &Y,
        ent: Option<&[String]>,
        cmd: Option<&[String]>,
        wh: &str,
    ) {
        let strs = |v: &Y| -> Vec<String> {
            match v {
                Y::Seq(a) => a.iter().map(pstr).collect(),
                Y::Str(s) => s.chars().map(|c| c.to_string()).collect(),
                _ => Vec::new(),
            }
        };
        let e: Vec<String> = match ent {
            Some(e) => e.to_vec(),
            None => strs(cfg.getn("Entrypoint")),
        };
        let c: Vec<String> = match (cmd, ent) {
            (Some(c), _) => c.to_vec(),
            (None, Some(_)) => Vec::new(),
            (None, None) => strs(cfg.getn("Cmd")),
        };
        let argv: Vec<String> = e.into_iter().chain(c).collect();
        if argv.is_empty() {
            self.w.warn("job", format!("{wh}: is a one-shot job but its command is unknown (image not resolved); fill in the job command in the dependents' setup:"));
        }
        svc.job = Some(argv);
        svc.entrypoint = Some(vec![
            "/.hydo/busybox".into(),
            "sleep".into(),
            "2147483647".into(),
        ]);
        svc.cmd = None;
        if let Some(o) = svc.once.clone() {
            svc.comments.push(o);
            return;
        }
        let text = match svc.job_kind.as_deref() {
            None => "a one-shot job (others depend on it with service_completed_successfully): it idles here, its command runs in the setup: of each service that waits for it, and job: true keeps the explorer's faults off it",
            Some("provision") => "a one-shot job: it idles here, its command runs once in provision: (after every service is ready, before the snapshot every schedule starts from), and job: true keeps the explorer's faults off it",
            Some("cron") => "a one-shot job on a timetable: it idles here and hydo runs its command nowhere by itself; run it from the workload where the test needs it (`hydo-oci <service> <command>`). job: true keeps the explorer's faults off it",
            Some(_) => "a one-shot job: it idles here, its command runs in the setup: of each service that waits for it (before the service's own command, once per boot), and job: true keeps the explorer's faults off it",
        };
        svc.comments.push(text.into());
    }

    /// The service's restart policy in Compose's words and where it came from: `deploy.
    /// restart_policy` when it is set (Compose then ignores `restart:`), else `restart:`.
    fn restart_of(&mut self, s: &Y, wh: &str) -> (Option<String>, String) {
        let rp = s.getn("deploy").getn("restart_policy").clone();
        if let Some(c) = rp.get("condition").filter(|c| !c.is_none()) {
            let cond = pstr(c);
            let max = rp.get("max_attempts").and_then(int_of).filter(|n| *n > 0);
            let r = match cond.as_str() {
                "none" => Some("no".to_string()),
                "any" => Some("always".to_string()),
                "on-failure" => Some(match max {
                    Some(n) => format!("on-failure:{n}"),
                    None => "on-failure".to_string(),
                }),
                _ => None,
            };
            if r.is_none() {
                self.w.warn(
                    "deploy",
                    format!("{wh}: deploy.restart_policy.condition {cond}: not none, on-failure or any; no restart policy written"),
                );
            }
            for k in ["delay", "window"] {
                if rp.get(k).is_some_and(|v| !v.is_none()) {
                    self.w.warn(
                        "deploy",
                        format!("{wh}: deploy.restart_policy.{k} ignored: hydo waits Docker's own restart delays (100 ms, doubled after each restart, at most 60 s)"),
                    );
                }
            }
            return (r, format!("deploy.restart_policy.condition {cond}"));
        }
        match s.get("restart").filter(|v| !v.is_none()) {
            None => (None, String::new()),
            Some(v) => {
                let r = compose_restart(v);
                if r.is_none() {
                    self.w.warn(
                        "restart",
                        format!("{wh}: restart: {}: not a Compose restart policy (no, always, on-failure[:max], unless-stopped); no restart policy written", pstr(v)),
                    );
                }
                (r, format!("restart: {}", pstr(v)))
            }
        }
    }

    fn readiness(&mut self, svc: &mut Svc, s: &Y, cfg: &Y, wh: &str) -> R<()> {
        if let Some(r) = s
            .get("x-hydo-ready")
            .filter(|v| v.truthy() && self.o.origin.is_some())
        {
            // a converted document's own check (M243): {addr} and {svc} are this service's
            let addr = if svc.addr.is_empty() {
                "127.0.0.1".to_string()
            } else {
                svc.addr.clone()
            };
            svc.ready = pstr(r).replace("{addr}", &addr).replace("{svc}", &svc.name);
            svc.ready_timeout = s.get("x-hydo-ready-timeout").and_then(int_of);
            if let Some(f) = s.get("x-hydo-ready-from").filter(|v| v.truthy()) {
                svc.comments.push(format!("ready: {}", pstr(f)));
            }
            return Ok(());
        }
        let mut hc = s.get("healthcheck").cloned();
        let mut src = match s
            .get("x-hydo-ready-from")
            .filter(|_| self.o.origin.is_some())
        {
            Some(f) => pstr(f),
            None => "Compose healthcheck".to_string(),
        };
        let use_image = match &hc {
            None | Some(Y::Null) => true,
            Some(h) if h.is_map() => !h.has("test") && !h.getn("disable").truthy(),
            _ => false,
        };
        if use_image {
            let ih = cfg.getn("Healthcheck");
            if ih.truthy() && ih.getn("Test").truthy() {
                let ns = |k: &str| -> Y {
                    let v = int_of(ih.getn(k)).unwrap_or(0).div_euclid(1_000_000_000);
                    if v == 0 {
                        Y::Null
                    } else {
                        Y::Int(v)
                    }
                };
                hc = Some(Y::Map(vec![
                    (Y::s("test"), ih.getn("Test").clone()),
                    (Y::s("timeout"), ns("Timeout")),
                    (Y::s("interval"), ns("Interval")),
                    (Y::s("retries"), ih.getn("Retries").clone()),
                    (Y::s("start_period"), ns("StartPeriod")),
                ]));
                src = "the image's HEALTHCHECK".to_string();
            }
        }
        let mut test: Option<Vec<String>> = None;
        if let Some(h) = hc
            .as_ref()
            .filter(|h| h.is_map() && !h.getn("disable").truthy())
        {
            match h.getn("test") {
                Y::Seq(t) if !t.is_empty() => {
                    let t0 = pstr(&t[0]);
                    if t[0] == Y::s("NONE") {
                        test = None;
                    } else if t[0] == Y::s("CMD") {
                        test = Some(t[1..].iter().map(|x| unesc(&pstr(x))).collect());
                    } else if t[0] == Y::s("CMD-SHELL") {
                        let j = t[1..].iter().map(pstr).collect::<Vec<_>>().join(" ");
                        test = Some(vec!["/bin/sh".into(), "-c".into(), unesc(&j)]);
                    } else {
                        let _ = t0;
                        test = Some(t.iter().map(|x| unesc(&pstr(x))).collect());
                    }
                }
                Y::Str(t) if !t.is_empty() => {
                    test = Some(vec!["/bin/sh".into(), "-c".into(), unesc(t)]);
                }
                _ => {}
            }
        }
        let hn = svc.name.clone();
        if let Some(test) = test.filter(|t| !t.is_empty()) {
            let h = hc.unwrap_or(Y::Null);
            let to = duration_s(h.get("timeout"), 30)?;
            // Milestone 472 (tentative number): no `chpst -u <user>` before the check. From the
            // fingerprint epoch 8 the service's `hydo-oci` runs its own readiness check as the
            // service's user (`guest.ready_as_user`, Milestone 431), and busybox `chpst -u` of a
            // user that is not root stops at `setgroups` with status 1: Twenty's server, whose
            // image runs as 1000, never passed its check, on hvx and on KVM alike
            let words: Vec<String> = test.iter().map(|x| shlex::quote(x)).collect();
            svc.ready = format!("timeout {} hydo-oci {hn} {}", to.min(30), words.join(" "));
            let retries = {
                let r = h.getn("retries");
                if r.truthy() {
                    int_of(r).ok_or_else(|| {
                        ComposeError(format!(
                            "{wh}: healthcheck retries {}: not a number",
                            pstr(r)
                        ))
                    })?
                } else {
                    3
                }
            };
            let budget = duration_s(h.get("start_period"), 0)?
                + duration_s(h.get("interval"), 30)? * retries;
            svc.ready_timeout = Some(120.max(600.min(budget + 60)));
            svc.comments.push(format!("ready: from {src}"));
        } else if let Some(p) = svc.port.filter(|p| *p != 0) {
            svc.ready = format!("nc -z -w 2 {} {p}", svc.addr);
            svc.comments.push("ready: no healthcheck; a TCP connect to its port (TODO: a real readiness check, e.g. a query, if the port opens before the service can serve)".into());
        } else {
            svc.ready = "true".into();
            svc.comments
                .push("ready: TODO no healthcheck and no port -- `true` means started".into());
            if svc.job.is_none() {
                self.w.warn("healthcheck", format!("{wh}: no healthcheck and no port: readiness is just `started`; write a ready: check"));
            }
        }
        Ok(())
    }

    fn add_mount(
        &mut self,
        mts: &mut Vec<Mount>,
        seen: &mut Vec<String>,
        mut m: Mount,
        what: &str,
        wh: &str,
    ) -> bool {
        let d = hydo_manifest::py::normpath(&m.dst);
        if !match_dollar(path_ok_re(), &d) {
            self.w.warn("volumes", format!("{wh}: {what} target {} has characters hydo cannot mount (spaces, quotes); skipped", hydo_manifest::py::repr_str(&d)));
            return false;
        }
        let on_vol = m
            .src
            .as_deref()
            .is_some_and(|s| s.starts_with("/data/vol/"));
        // Milestone 551 (tentative number): every volume of the Compose file on /data, named or
        // anonymous, is a folder of its own, as Docker's volume is. Before, a service's one volume
        // on /data (Dufs's `dufs-data:/data`) was left out unless another service had a volume
        // too, and the service saw the data disk's root: its lost+found, hydo's `.hydo` folder of
        // the overlays, and every bind folder of the other services under `vol/`. A file server
        // that serves its /data listed them all
        let own_volume = what.starts_with("volume ") && on_vol;
        // Milestone 427: a bind or the image's VOLUME on /data, while the data disk holds other
        // services' volumes (Redis's entrypoint chowns everything under its /data, which took
        // over PostgreSQL's folder beside it)
        let own_other = !own_volume
            && self.data_used
            && (what == "image VOLUME" || what == "image WORKDIR" || what.starts_with("bind "))
            && on_vol;
        // Milestone 503 (tentative number): an image's working folder /data that it does not
        // declare a volume holds what the image put there (Linkwarden keeps its program in it)
        let workdir = what == "image WORKDIR" && on_vol;
        if d == "/data" && (own_volume || own_other || workdir) {
            // hydo-build mounts a data-disk directory over the image's /data
            self.notes.push(format!(
                "{wh}: {what} on /data: {}, so it is mounted as this service's /data",
                if own_volume && self.own_data && what != "volume (anonymous)" {
                    self.own_data_why
                } else if own_volume {
                    "a Compose volume is a folder of its own, as Docker's is, and the data disk's root holds other folders"
                } else if own_other {
                    "the data disk also holds other services' volumes"
                } else {
                    "the image works there and may keep its program there"
                }
            ));
            m.dst = d.clone();
            // Milestone 503 (tentative number): the image's working folder keeps the image's
            // files, as Docker's writable layer does (copy_up from the image's own /data);
            // a volume starts as Docker's does from the data disk's folder
            m.copy_up = workdir;
            seen.push(d);
            // before any mount under /data/, which it would hide (Linkwarden's bind
            // `./data:/data/data` comes first in its Compose file)
            let at = mts
                .iter()
                .position(|x| x.dst.starts_with("/data/"))
                .unwrap_or(mts.len());
            mts.insert(at, m);
            return true;
        }
        // Milestone 431: a mount on /tmp is kept (each image service has its own /tmp since
        // Milestone 331, and the mount takes its place)
        if matches!(d.as_str(), "/" | "/proc" | "/sys" | "/dev" | "/data") {
            if d == "/data" {
                self.w.warn("volumes", format!("{wh}: {what} on /data: the image's /data is already the data disk's root (shared by every service); the mount was not added"));
            } else {
                self.w.warn(
                    "volumes",
                    format!("{wh}: {what} on {d} cannot be mounted; skipped"),
                );
            }
            return false;
        }
        if seen.contains(&d) {
            mts.retain(|x| x.dst != d);
        }
        seen.push(d.clone());
        m.dst = d;
        mts.push(m);
        true
    }

    fn mounts(&mut self, svc: &mut Svc, s: &Y, cfg: &Y, n: &str, wh: &str) -> R<()> {
        // Milestone 512 (tentative number): Compose's shm_size is the size of the /dev/shm tmpfs
        // (Docker's 64 MiB without it)
        let shm = match s.get("shm_size").filter(|x| !x.is_none()) {
            None => "64m".to_string(),
            Some(x) => match shm_size(x) {
                Some(z) => z,
                None => {
                    self.w.warn(
                        "shm_size",
                        format!(
                            "{wh}: shm_size: {} is not a size (a number of bytes, or a number with b, k, m or g); /dev/shm keeps Docker's 64 MiB",
                            pstr(x)
                        ),
                    );
                    "64m".to_string()
                }
            },
        };
        let mut mts = vec![
            Mount::src("/etc/hosts", "/etc/hosts", false),
            Mount {
                tmpfs: true,
                dst: "/run".into(),
                copy_up: true,
                ..Default::default()
            },
            Mount::tmpfs("/dev/shm", Some(shm)),
            // Milestone 427: Mattermost removes its old socket in /var/tmp at every start, and
            // stopped with "read-only file system"; a container's /var/tmp is writable
            Mount {
                tmpfs: true,
                dst: "/var/tmp".into(),
                copy_up: true,
                ..Default::default()
            },
        ];
        let mut seen: Vec<String> = vec![
            "/etc/hosts".into(),
            "/run".into(),
            "/dev/shm".into(),
            "/var/tmp".into(),
        ];
        svc.keeps_data = keeps_data(s, cfg);
        for v in as_list(s.get("volumes")) {
            self.volume(&v, &mut mts, &mut seen, n, wh)?;
        }
        static SZ: OnceLock<Regex> = OnceLock::new();
        let sz = SZ.get_or_init(|| re(r"size=(\d+[kmg]?)"));
        for v in as_list(s.get("tmpfs")) {
            let vs = pstr(&v);
            let (p, opt) = vs.split_once(':').unwrap_or((&vs, ""));
            let size = sz.captures(opt).map(|c| c[1].to_string());
            self.add_mount(&mut mts, &mut seen, Mount::tmpfs(p, size), "tmpfs", wh);
        }
        for sec in as_list(s.get("secrets")) {
            let (name, tgt) = if sec.is_map() {
                (sec.getn("source").clone(), sec.getn("target").clone())
            } else {
                (Y::Str(pstr(&sec)), Y::Null)
            };
            let secrets = self.doc.getn("secrets").clone();
            let d = secrets
                .map_items()
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.clone())
                .filter(Y::truthy)
                .unwrap_or(Y::Map(vec![]));
            let tgt = match &tgt {
                Y::Str(t) if t.starts_with('/') => t.clone(),
                t => format!(
                    "/run/secrets/{}",
                    if t.truthy() { pstr(t) } else { pstr(&name) }
                ),
            };
            let file = d.getn("file");
            let from_env = d.getn("environment");
            if !file.truthy() && from_env.truthy() {
                // Milestone 499 (tentative number): a secret whose value is an environment
                // variable of Compose (`environment: WAKAPI_DB_PASSWORD`), which the guide has a
                // person set. Wakapi's database and server share `db_password` this way, and
                // PostgreSQL stopped at its start without the file. The value comes from `.env`,
                // else a test secret; the file is in the root (`root.text`)
                let var = pstr(from_env);
                let sname = pstr(&name);
                let value = match self.interp.get(&var, &mut self.w).filter(|v| !v.is_empty()) {
                    Some(v) => v,
                    None => {
                        let (t, how) = interp::documented_secret(&var, None, &self.interp.docs);
                        self.w.warn(
                            "secrets",
                            format!("{wh}: secret {sname} comes from ${{{var}}}, which is not set; it became the test secret {t}{how} (the guide has a person set it)"),
                        );
                        svc.comments.push(format!(
                            "secret {sname}: ${{{var}}} was not set, so the file holds a test secret{how} (hydo compose)"
                        ));
                        t
                    }
                };
                let gp = format!("/etc/hydo/compose/secret/{}", safe_name(&sname));
                if !self.texts.iter().any(|(p, _)| *p == gp) {
                    self.texts.push((gp.clone(), value));
                }
                self.add_mount(
                    &mut mts,
                    &mut seen,
                    Mount::src(&gp, &tgt, false),
                    &format!("secret {sname}"),
                    wh,
                );
                continue;
            }
            if !file.truthy() {
                self.w.warn("secrets", format!("{wh}: secret {} has no file: (external secrets are not supported); skipped", pstr(&name)));
                continue;
            }
            let f = pstr(file);
            let src = if isabs(&f) { f } else { join(&self.cdir, &f) };
            if let Some(gp) = self.copy_bind(&src) {
                self.add_mount(
                    &mut mts,
                    &mut seen,
                    Mount::src(&gp, &tgt, false),
                    &format!("secret {}", pstr(&name)),
                    wh,
                );
            }
        }
        let covered: Vec<String> = mts.iter().map(|m| m.dst.clone()).collect();
        let mut vols: Vec<String> = cfg.getn("Volumes").iter_keys().iter().map(pstr).collect();
        // Milestone 437 (tentative number): an image that works in /data without declaring it a
        // volume (redis 8: WORKDIR /data, and the entrypoint chowns everything under it) takes
        // over the data disk's root the same way
        if hydo_manifest::py::normpath(&pstr(cfg.getn("WorkingDir"))) == "/data"
            && !vols
                .iter()
                .any(|v| hydo_manifest::py::normpath(v) == "/data")
            && s.get("working_dir").is_none_or(Y::is_none)
        {
            vols.push("/data".into());
        }
        let declared: Vec<String> = cfg.getn("Volumes").iter_keys().iter().map(pstr).collect();
        vols.sort();
        for v in vols {
            let vv = hydo_manifest::py::normpath(&v);
            if covered.contains(&vv)
                || covered
                    .iter()
                    .any(|c| c != "/" && vv.starts_with(&format!("{c}/")))
            {
                continue;
            }
            // Milestone 503 (tentative number): not for a working folder, whose files the image
            // keeps there (the data disk's root has none of them)
            if vv == "/data" && !self.data_used && declared.contains(&v) {
                continue; // the image's /data is the data disk anyway
            }
            // Otherwise the data disk holds other services' volumes, and an image that takes
            // over its /data (Redis's entrypoint chowns everything under it) would take them
            // over too: the image's /data gets an anonymous volume of its own.
            let k = format!("anon-{n}-{}", vv.trim_matches('/').replace('/', "-"));
            let what = if declared.contains(&v) {
                "image VOLUME"
            } else {
                "image WORKDIR"
            };
            if self.add_mount(
                &mut mts,
                &mut seen,
                Mount::src(&format!("/data/vol/{k}"), &vv, true),
                what,
                wh,
            ) {
                self.data_dirs.push(format!("vol/{k}"));
            }
            svc.comments.push(if declared.contains(&v) {
                format!("the image declares VOLUME {vv}: an anonymous volume on the data disk")
            } else {
                format!(
                    "the image works in {vv} (its WORKDIR): a folder of its own on the data disk"
                )
            });
        }
        // Milestone 427: a user other than root writes to its home (pm2 keeps ~/.pm2 there),
        // which Docker's writable container layer allows and the read-only root does not. The
        // build puts a tmpfs with the image's files on the home that /etc/passwd names.
        let user = match svc.user.clone().filter(|u| !u.is_empty()) {
            Some(u) => u,
            None if cfg.getn("User").truthy() => pstr(cfg.getn("User")),
            None => String::new(),
        };
        let name = user.split(':').next().unwrap_or("").trim().to_string();
        if !name.is_empty() && name != "root" && name != "0" {
            // Milestone 512 (tentative number): Docker lets it listen on a port below 1024
            if let Some(&p) = svc.listen.iter().find(|p| **p > 0 && **p < 1024) {
                if self.low_port.is_none()
                    && !svc
                        .sysctls
                        .iter()
                        .any(|x| x.name == "net.ipv4.ip_unprivileged_port_start")
                {
                    self.low_port = Some((n.to_string(), name.clone(), p));
                }
            }
            mts.insert(
                4,
                Mount {
                    tmpfs: true,
                    dst: "~".into(),
                    copy_up: true,
                    ..Default::default()
                },
            );
            svc.comments.push(format!(
                "the service runs as the user {name}: a writable tmpfs on its home (dst \"~\": \
                 the home that the image's /etc/passwd names), as Docker's writable container \
                 layer gives"
            ));
            // Milestone 445 (tentative number): php-fpm as www-data opens /proc/self/fd/2 for its
            // log, which a file of root's refuses; runc gives a container's output to its user
            svc.log_user = true;
            svc.comments.push(format!(
                "setup: its output file ($HYDO_LOG) writable for the user {name}, whose programs may open it again (/proc/self/fd/2), as runc gives a container's output to its user"
            ));
            // Milestone 495 (tentative number): the service's folders on the data disk belong to
            // its user while they are empty. Docker makes a missing bind folder as root, and an
            // image folder that a volume lacks too, so a service that is not root cannot write
            // there; the documentation then has a person `chown` the folder before the first
            // start (Vikunja's `chown 1000` of its files and database folders)
            for m in mts.iter_mut() {
                if !m.tmpfs
                    && m.src
                        .as_deref()
                        .is_some_and(|s| s.starts_with("/data/vol/"))
                {
                    m.owner_user = true;
                }
            }
            svc.owner_name = Some(name.clone());
        }
        svc.mounts = mts;
        Ok(())
    }

    /// Milestone 505 (tentative number): the text of a missing env file `p` from its example:
    /// the example that stands for `.env` beside the Compose file, with the test secrets that
    /// its placeholders got, or another example of `p`'s own. None for a file that is no env
    /// file or has no example.
    fn env_file_text(&self, p: &str) -> Option<String> {
        let name = hydo_manifest::py::basename(p);
        if !(name.starts_with(".env") || name.ends_with(".env")) {
            return None;
        }
        let dot = join(&self.cdir, ".env");
        let (ex, changed) = match &self.dot_example {
            Some((ex, changed))
                if hydo_manifest::py::normpath(p) == hydo_manifest::py::normpath(&dot) =>
            {
                (ex.clone(), changed.clone())
            }
            _ => (
                example_beside(p)
                    .or_else(|| example_by_compose(p, &self.cpath))
                    .or_else(|| example_elsewhere(p, &self.cdir))?,
                Vec::new(),
            ),
        };
        let text = std::fs::read_to_string(&ex).ok()?;
        let mut out = String::new();
        for l in text.lines() {
            let t = l.trim_start();
            let t = t.strip_prefix("export ").unwrap_or(t);
            match t
                .split_once('=')
                .and_then(|(k, _)| changed.iter().find(|(x, _)| x == k.trim()))
            {
                Some((k, v)) => out.push_str(&format!("{k}={v}")),
                None => out.push_str(l),
            }
            out.push('\n');
        }
        Some(out)
    }

    fn copy_bind(&mut self, src: &str) -> Option<String> {
        if !exists(src) {
            return None;
        }
        for sp in SPECIAL_HOST {
            if src == *sp || src.starts_with(&format!("{sp}/")) {
                return None;
            }
        }
        if let Some((_, g)) = self.bind_files.iter().find(|(s0, _)| s0 == src) {
            return Some(g.clone());
        }
        let k = self.bind_files.len();
        let b = hydo_manifest::py::basename(src.trim_end_matches('/'));
        let base = safe_name(if b.is_empty() { "root" } else { &b });
        let gp = format!("/etc/hydo/compose/bind/{k}-{base}");
        self.bind_files.push((src.to_string(), gp.clone()));
        Some(gp)
    }

    fn volume(
        &mut self,
        v: &Y,
        mts: &mut Vec<Mount>,
        seen: &mut Vec<String>,
        n: &str,
        wh: &str,
    ) -> R<()> {
        let mut ro = false;
        // a Docker named volume takes the image's content on first use; a Kubernetes volume
        // starts empty (x-hydo-copy-up: false, M243)
        let mut copy_up = true;
        let (typ, src, tgt): (String, Y, Y);
        if v.is_map() {
            typ = pstr(v.get("type").unwrap_or(&Y::s("volume")));
            src = v.getn("source").clone();
            tgt = v.getn("target").clone();
            ro = v.getn("read_only").truthy();
            if self.o.origin.is_some() && v.get("x-hydo-copy-up") == Some(&Y::Bool(false)) {
                copy_up = false;
            }
            if typ == "tmpfs" {
                let sz = v.getn("tmpfs").getn("size").clone();
                let size = if sz.truthy() { Some(pstr(&sz)) } else { None };
                let Y::Str(t) = &tgt else {
                    return err(format!("{wh}: tmpfs volume {} has no target", repr(v)));
                };
                self.add_mount(mts, seen, Mount::tmpfs(t, size), "tmpfs", wh);
                return Ok(());
            }
            if typ != "volume" && typ != "bind" {
                self.w.warn(
                    "volumes",
                    format!("{wh}: volume type {typ} not supported; skipped"),
                );
                return Ok(());
            }
        } else {
            let vs = pstr(v);
            let parts: Vec<&str> = vs.split(':').collect();
            if parts.len() == 1 {
                typ = "volume".into();
                src = Y::Null;
                tgt = Y::s(parts[0]);
            } else {
                src = Y::s(parts[0]);
                tgt = Y::s(parts[1]);
                ro = parts.len() > 2 && parts[2].split(',').any(|x| x == "ro");
                typ = if parts[0].starts_with(['.', '/', '~']) {
                    "bind"
                } else {
                    "volume"
                }
                .into();
            }
        }
        let tgt_s = pstr(&tgt);
        if !tgt.truthy() || !tgt_s.starts_with('/') {
            self.w.warn(
                "volumes",
                format!("{wh}: volume {}: no absolute target; skipped", repr(v)),
            );
            return Ok(());
        }
        if typ == "volume" {
            let k = if src.truthy() {
                let Y::Str(ss) = &src else {
                    return err(format!(
                        "{wh}: volume source {} is not a string",
                        repr(&src)
                    ));
                };
                if !self.doc.getn("volumes").contains(&src) {
                    self.w.warn(
                        "volumes",
                        format!("{wh}: volume {ss} is not declared under the top-level volumes:"),
                    );
                }
                safe_name(ss)
            } else {
                format!("anon-{n}-{}", tgt_s.trim_matches('/').replace('/', "-"))
            };
            if ro {
                self.notes.push(format!(
                    "{wh}: volume {} is mounted read-write in the guest (:ro is not enforced)",
                    pstr(&src)
                ));
            }
            let what = format!(
                "volume {}",
                if src.truthy() {
                    pstr(&src)
                } else {
                    "(anonymous)".into()
                }
            );
            // Milestone 363: a volume whose mount was not added (on /data, the data disk's root)
            // gets no folder of `data.dirs`, which no service would use
            if self.add_mount(
                mts,
                seen,
                Mount::src(&format!("/data/vol/{k}"), &tgt_s, copy_up),
                &what,
                wh,
            ) {
                self.data_dirs.push(format!("vol/{k}"));
            }
            return Ok(());
        }
        let Y::Str(srcs) = &src else {
            return err(format!("{wh}: bind mount {} has no source", repr(v)));
        };
        let mut p = expanduser(srcs);
        if !isabs(&p) {
            p = hydo_manifest::py::normpath(&join(&self.cdir, &p));
        }
        for sp in SPECIAL_HOST {
            if p == *sp || p.starts_with(&format!("{sp}/")) {
                let extra = if sp.contains("time") {
                    " (the guest's clock is UTC)"
                } else if sp.contains("docker") {
                    " (there is no Docker daemon inside)"
                } else {
                    ""
                };
                self.w.warn("volumes", format!("{wh}: bind mount of the host's {sp} skipped: the guest is a separate machine{extra}"));
                return Ok(());
            }
        }
        if !exists(&p) {
            let r = relpath(&p, &self.cdir);
            let r = r.trim_matches(['.', '/']);
            let k = format!("bind-{}", safe_name(if r.is_empty() { n } else { r }));
            // Milestone 505 (tentative number): a missing env file with an example (LinkAce's
            // `./.env:/app/.env`, whose guide copies `.env.docker.production` to `.env`): the
            // example's text, with the import's test secrets, on the data disk, where the program
            // may write it (LinkAce writes its new APP_KEY there); Docker's empty directory
            // stopped the mount on the image's file
            if let Some(text) = self.env_file_text(&p) {
                let base = hydo_manifest::py::basename(&p);
                let gp = format!(
                    "/etc/hydo/compose/bind/{}-{}",
                    self.bind_files.len() + self.texts.len(),
                    safe_name(&base)
                );
                let file = format!("/data/vol/{k}/{base}");
                self.w.warn("volumes", format!("{wh}: bind mount source {srcs} does not exist: it is the project's example of it, which the guide copies there, as a file on the data disk, {file}"));
                if self.add_mount(
                    mts,
                    seen,
                    Mount::src(&file, &tgt_s, false),
                    &format!("bind {srcs}"),
                    wh,
                ) {
                    self.data_dirs.push(format!("vol/{k}"));
                    self.texts.push((gp.clone(), text));
                    self.seeds.push((
                        n.to_string(),
                        format!("[ -e {file} ] || {{ cp {gp} {file} && chmod 0666 {file}; }}"),
                    ));
                }
                return Ok(());
            }
            self.w.warn("volumes", format!("{wh}: bind mount source {srcs} does not exist (Docker would create an empty directory): it is an empty directory on the data disk, /data/vol/{k}"));
            if self.add_mount(
                mts,
                seen,
                Mount::src(&format!("/data/vol/{k}"), &tgt_s, false),
                &format!("bind {srcs}"),
                wh,
            ) {
                self.data_dirs.push(format!("vol/{k}"));
            }
            return Ok(());
        }
        if Path::new(&p).is_dir() && !ro {
            self.w.warn("volumes", format!("{wh}: bind mount {srcs}:{tgt_s} is copied into the READ-ONLY root at build time; if the program writes there, make it a named volume (then it lives on the data disk)"));
        }
        if let Some(gp) = self.copy_bind(&p) {
            self.add_mount(
                mts,
                seen,
                Mount::src(&gp, &tgt_s, false),
                &format!("bind {srcs}"),
                wh,
            );
        }
        Ok(())
    }

    fn port_collisions(&mut self) {
        let mut by: Vec<(i128, Vec<String>)> = Vec::new();
        for s in &self.svcs {
            for p in &s.listen {
                match by.iter_mut().find(|(x, _)| x == p) {
                    Some(e) => e.1.push(s.name.clone()),
                    None => by.push((*p, vec![s.name.clone()])),
                }
            }
        }
        by.sort_by_key(|x| x.0);
        for (p, ss) in by {
            if ss.len() > 1 {
                let addrs: Vec<String> = ss
                    .iter()
                    .map(|x| {
                        let a = self
                            .svcs
                            .iter()
                            .find(|y| y.name == *x)
                            .map(|y| y.addr.clone())
                            .unwrap_or_default();
                        format!("{x}={a}")
                    })
                    .collect();
                self.w.warn("ports", format!("services {} all use container port {p}. In Compose each has its own network; in the guest they share one, so if they listen on 0.0.0.0:{p} only the first starts. Make each listen on its own addr: ({}) or move one to another port, e.g. with env:/cmd:", ss.join(", "), addrs.join(", ")));
            }
        }
    }

    // ------------------------------------------------------------ output

    /// Milestone 556 (tentative number): the nodes of one cluster ([`start::Plan::peers`]) start
    /// together: each after the first gets `start_after: started`, so the host controller starts
    /// them all and only then runs their readiness checks, in the start order. Docker starts
    /// every service without `depends_on` at once, and its healthcheck holds back only a service
    /// that waits with `condition: service_healthy`, which a node without `depends_on` does not.
    /// A cluster whose HTTP API opens only when its peers have joined (Dkron's three servers)
    /// never became ready when hydo waited for the first node alone (bug campaign Z). Only nodes
    /// that are next to each other in the start order start so: another service between them
    /// would start before its own dependencies are ready. Only from the fingerprint epoch 12
    /// ([`hydo_image::EpochDefaults::start_settle`]), whose host controller starts such a run in
    /// turn: started at one instant, Dkron's three servers each joined the others before it
    /// listened for their joins, and none bootstrapped the cluster.
    fn start_peers_together(&mut self) {
        if !hydo_image::defaults(hydo_image::EPOCH, "x86_64").start_settle {
            return;
        }
        let list: Vec<serde_json::Value> = self
            .svcs
            .iter()
            .map(|s| serde_json::json!({"name": s.name, "depends_on": s.depends_on}))
            .collect();
        let Ok(order) = hydo_manifest::service_order(&serde_json::Value::Array(list)) else {
            return;
        };
        for set in self.start.peers.clone() {
            let names: Vec<String> = set
                .iter()
                .filter_map(|c| self.name_of(c).cloned())
                .collect();
            if names.len() != set.len() || names.len() < 2 {
                continue;
            }
            let mut at: Vec<usize> = names
                .iter()
                .filter_map(|n| order.iter().position(|o| o == n))
                .collect();
            at.sort();
            if at.len() != names.len() || at[at.len() - 1] - at[0] != at.len() - 1 {
                continue;
            }
            let first = order[at[0]].clone();
            let all = start::and_words(&order[at[0]..=at[at.len() - 1]]);
            for s in self.svcs.iter_mut() {
                if !names.contains(&s.name) || s.name == first || s.start_started {
                    continue;
                }
                s.start_started = true;
                s.start_peer = true;
                s.start_why = format!(
                    "{all} run one image and name each other, the nodes of one cluster, without depends_on: Docker starts them at once"
                );
                s.comments.push(format!(
                    "start_after: started: {all} run one image and name each other (the nodes of one cluster) and have no depends_on, so Docker starts them without waiting for each other; hydo starts them in turn, 2 s apart, and then checks each one's readiness, so a node that answers only once its peers joined becomes ready (Milestone 556)"
                ));
            }
        }
    }

    fn emit(&mut self) -> String {
        self.start_peers_together();
        let raw_name = match (&self.o.name, self.doc.get("name")) {
            (Some(n), _) if !n.is_empty() => n.clone(),
            (_, Some(n)) if n.truthy() => pstr(n),
            _ => {
                let b = hydo_manifest::py::basename(&self.cdir);
                if b.is_empty() {
                    "compose".into()
                } else {
                    b
                }
            }
        };
        let name: String = raw_name
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let mut name = name.trim_matches('-').to_string();
        if name.is_empty() || !name.starts_with(|c: char| c.is_alphabetic()) {
            name = format!("c-{name}");
        }
        let mut ram = 1024.max((self.ram + 255).div_euclid(256) * 256);
        let max = hydo_manifest::RAM_MIB_MAX;
        if ram > max {
            self.w.warn("ram", format!("the services need about {ram} MiB; hydo's guest has at most {max} MiB (guest.ram_mib was set to {max})"));
            ram = max;
        }
        let data_mib = 512.max((self.data_mib + 255).div_euclid(256) * 256);
        // job commands go into the dependents' setup
        let jobs: Vec<Svc> = self
            .svcs
            .iter()
            .filter(|s| s.job.is_some())
            .cloned()
            .collect();
        for s in self.svcs.iter_mut() {
            let mut pre = Vec::new();
            for d in &s.depends_on {
                if let Some(j) = jobs.iter().find(|j| j.name == *d) {
                    let u = match &j.user {
                        Some(u) if !u.is_empty() => u.clone(),
                        _ => {
                            let u = settings_platform(j.info.getn("platforms"))
                                .getn("config")
                                .getn("User")
                                .clone();
                            if u.truthy() {
                                pstr(&u)
                            } else {
                                String::new()
                            }
                        }
                    };
                    let mut argv: Vec<String> =
                        if !u.is_empty() && !matches!(u.as_str(), "root" | "0" | "0:0") {
                            vec!["/.hydo/busybox".into(), "chpst".into(), "-u".into(), u]
                        } else {
                            Vec::new()
                        };
                    let jc = j.job.clone().unwrap_or_default();
                    if jc.is_empty() {
                        argv.push("TODO-job-command".into());
                    } else {
                        argv.extend(jc);
                    }
                    let q: Vec<String> = argv.iter().map(|x| shlex::quote(x)).collect();
                    if j.once.is_some() {
                        // Milestone 435: once for the data disk, as Docker never runs a finished
                        // one-shot container again (a recovery boot finds the mark)
                        pre.push(format!("[ -f /data/.hydo/job.{d}.done ] || {{ hydo-oci {d} {} && mkdir -p /data/.hydo && : > /data/.hydo/job.{d}.done && sync; }}", q.join(" ")));
                    } else {
                        pre.push(format!("[ -f /tmp/hydo/job.{d}.done ] || {{ hydo-oci {d} {} && : > /tmp/hydo/job.{d}.done; }}", q.join(" ")));
                    }
                }
            }
            // Milestone 505 (tentative number): the files that the service's binds take from
            // the root once, before its own setup
            let seeds: Vec<String> = self
                .seeds
                .iter()
                .filter(|(n, _)| *n == s.name)
                .map(|(_, c)| c.clone())
                .collect();
            if !seeds.is_empty() {
                let mine = seeds.join(" && ");
                s.setup_pre = Some(match s.setup_pre.take() {
                    Some(p) => format!("{mine} && {{ {p}; }}"),
                    None => mine,
                });
            }
            let jobs_text = (!pre.is_empty()).then(|| pre.join(" && "));
            s.setup = match (&s.setup_pre, jobs_text) {
                // a converted document's own commands first, then the jobs, each a group of its
                // own, so that a failure of the first never runs the jobs (M243)
                (Some(p), Some(j)) => Some(format!("{{ {p}; }} && {{ {j}; }}")),
                (Some(p), None) => Some(p.clone()),
                (None, Some(j)) => Some(j),
                (None, None) => s.setup.take(),
            };
            if s.log_user {
                const LOG: &str = "touch \"$HYDO_LOG\" && chmod 0666 \"$HYDO_LOG\"";
                s.setup = Some(match s.setup.take().filter(|x| !x.is_empty()) {
                    Some(x) => format!("{LOG} && {{ {x}; }}"),
                    None => LOG.to_string(),
                });
            }
        }
        // jobs that run once in provision: (a converted document's x-hydo-job: provision)
        let mut provision: Vec<String> = Vec::new();
        for j in self
            .svcs
            .iter()
            .filter(|j| j.job_kind.as_deref() == Some("provision"))
        {
            let jc = j.job.clone().unwrap_or_default();
            let mut argv: Vec<String> = match j.user.as_deref() {
                Some(u) if !u.is_empty() && !matches!(u, "root" | "0" | "0:0") => {
                    vec![
                        "/.hydo/busybox".into(),
                        "chpst".into(),
                        "-u".into(),
                        u.into(),
                    ]
                }
                _ => Vec::new(),
            };
            if jc.is_empty() {
                argv.push("TODO-job-command".into());
            } else {
                argv.extend(jc);
            }
            let q: Vec<String> = argv.iter().map(|x| shlex::quote(x)).collect();
            provision.push(format!("hydo-oci {} {}", j.name, q.join(" ")));
        }
        provision.extend(as_list(self.doc.get("x-hydo-provision")).iter().map(pstr));
        let mut l = String::new();
        if let Some(o) = &self.o.origin {
            l.push_str(&comment(&format!(
                "Generated by {} from {}.\nA STARTING POINT: the services, images, readiness checks and volumes come from the\nmanifests; the workload and the invariant below are placeholders (search for TODO).\n{} explains every mapping.\n\n1. sh {}           # fetch the images by digest (needs network, once)\n2. delete workload.run and the TODO invariant below (keep workload.steps and\n   workload.timeout), and write the test as commands in hydo/workload/ and hydo/checks/\n   (or a test: section): hydo guide workflow\n3. hydo build {}",
                o.tool,
                o.from,
                o.reference,
                self.out_dir_file("fetch-images.sh"),
                self.out_dir_file(&hydo_manifest::py::basename(&self.out))
            ), 0));
        } else {
            l.push_str(&comment(&format!(
            "Generated by hydo compose from {}.\nA STARTING POINT: the services, images, readiness checks and volumes come from the Compose\nfile; the workload and the invariant below are placeholders (search for TODO). `hydo guide\nservices` and MANIFEST.md, \"From Docker Compose\", explain every mapping.\n\n1. sh {}           # fetch the images by digest (needs network, once)\n2. delete workload.run and the TODO invariant below (keep workload.steps and\n   workload.timeout), and write the test as commands in hydo/workload/ and hydo/checks/\n   (or a test: section): hydo guide workflow\n3. hydo build {}",
            relpath(&self.cpath, &self.odir),
            self.out_dir_file("fetch-images.sh"),
            self.out_dir_file(&hydo_manifest::py::basename(&self.out))
        ), 0));
        }
        if !self.w.list.is_empty() {
            let body: Vec<String> = self.w.list.iter().map(|(_, t)| format!("- {t}")).collect();
            let tool = match &self.o.origin {
                Some(o) => o.tool.clone(),
                None => "hydo-compose".into(),
            };
            l.push_str("#\n");
            l.push_str(&comment(
                &format!("WARNINGS (also printed by {tool}):\n{}", body.join("\n")),
                0,
            ));
        }
        if !self.notes.is_empty() {
            let body: Vec<String> = self.notes.iter().map(|t| format!("- {t}")).collect();
            l.push_str("#\n");
            l.push_str(&comment(&format!("Notes:\n{}", body.join("\n")), 0));
        }
        // the project format (hydo-manifest model.rs): every document hydo writes names it
        l.push_str(&format!("format: {}\n", hydo_manifest::model::FORMAT));
        l.push_str(&format!("name: {name}\n"));
        l.push_str(&format!(
            "description: {}\n",
            q_str(&format!(
                "imported from {} ({} services); TODO: what is tested",
                match &self.o.origin {
                    Some(o) => o.title.clone(),
                    None => hydo_manifest::py::basename(&self.cpath),
                },
                self.svcs.len()
            ))
        ));
        if self.bridge {
            l.push_str("\nnetwork: bridge   # each service in its own network namespace at its addr: (MANIFEST.md \"Service networks\")\n");
        }
        l.push_str("\nguest:\n");
        l.push_str(&format!("  ram_mib: {ram}   # a guess: {} MiB for the services and the kernel; raise it if a service runs out\n", self.ram));
        let cs = hydo_manifest::new_clock_start(self.o.clock_start);
        l.push_str(&format!(
            "  clock_start: {cs}   # {} 00:00 UTC, the day of the import: the guest's clock starts here, after the images were built\n",
            hydo_manifest::utc_date(cs)
        ));
        if let Some((sv, u, p)) = &self.low_port {
            l.push_str(&format!("  container_sysctls: true   # {sv} runs as the user {u} and listens on port {p}, below 1024, as Docker lets it: net.ipv4.ip_unprivileged_port_start=0 in each service's network (the default from the fingerprint epoch 10)\n"));
        }
        if self.cpu.is_some() {
            l.push_str("  cpu: v3       # an image needs AVX/AVX2 (see the service's comment)\n");
        } else {
            l.push_str("  # cpu: v3     # uncomment if a service stops with \"invalid opcode\" (an image built for AVX2)\n");
        }
        l.push_str(&format!("\ndata:\n  size_mib: {data_mib}   # the data disk: every volume lives here (the fault target)\n"));
        let mut dd: Vec<String> = Vec::new();
        for d in &self.data_dirs {
            if !dd.contains(d) {
                dd.push(d.clone());
            }
        }
        if !dd.is_empty() {
            l.push_str(&format!("  dirs: {}\n", flow_list(&dd)));
        }
        l.push_str("\nroot:\n");
        if !self.bind_files.is_empty() {
            l.push_str(
                "  files:                 # bind-mount sources, copied into the read-only root\n",
            );
            for (src, gp) in &self.bind_files {
                let rs = relpath(src, &self.odir);
                l.push_str(&format!(
                    "    - {}\n",
                    flow_map(&[("src", Y::Str(rs)), ("dst", Y::s(gp))])
                ));
            }
        }
        let mut hosts =
            String::from("127.0.0.1 localhost\n::1 localhost ip6-localhost ip6-loopback\n");
        // Milestone 482 (tentative number): the guest's own host name (`hvm` on the Mac engine,
        // `(none)` on hvx and KVM), as Docker writes each container's host name into its
        // /etc/hosts; Kafka's broker stopped with `UnknownHostException: hvm` without it
        hosts.push_str(&own_name_line_all());
        for (ip, al) in &self.hosts {
            hosts.push_str(&format!("{ip} {}\n", al.join(" ")));
        }
        let texts: String = self
            .texts
            .iter()
            .map(|(p, t)| {
                if t.contains('\n') {
                    // Milestone 505 (tentative number): an env file's text from the project's
                    // example, for a bind of the missing file
                    block(t, 6).replacen(
                        "|\n",
                        &format!("    {p}: |   # hydo compose: the project's example of a missing env file\n"),
                        1,
                    )
                } else {
                    format!(
                        "    {p}: {}   # hydo compose: a Compose secret's value\n",
                        serde_json::Value::String(t.clone())
                    )
                }
            })
            .collect();
        l.push_str(&format!(
            "  text:\n{texts}    /etc/hosts: {}",
            block(&hosts, 6).replacen(
                "|\n",
                if self.o.origin.is_some() {
                    "|   # the guest's host name (hvm: the Mac, (none): hvx, KVM); Kubernetes Service and pod names -> each service's addr:\n"
                } else {
                    "|   # the guest's host name (hvm: the Mac, (none): hvx, KVM); Compose service names -> each service's addr:\n"
                },
                1
            )
        ));
        l.push_str(&self.share_images_lines());
        l.push_str("\nservices:\n");
        for s in &self.svcs {
            if s.origin.is_empty() {
                l.push_str(&comment(&format!("Compose service {}", s.compose), 2));
            }
            for c in &s.origin {
                l.push_str(&comment(c, 2));
            }
            for c in &s.comments {
                l.push_str(&comment(c, 2));
            }
            l.push_str(&format!("  - name: {}\n", s.name));
            match &s.image {
                Img::Two(a, b) => l.push_str(&format!(
                    "    image: {}\n",
                    flow_map(&[("x86_64", Y::s(a)), ("arm64", Y::s(b))])
                )),
                Img::One(a) => l.push_str(&format!("    image: {}\n", q_str(a))),
            }
            l.push_str(&format!("    image_ref: {}\n", q_str(&s.image_ref)));
            if !s.versions.is_empty() {
                // Milestone 392: the versions an upgrade switches the service to, on its data
                let own = s
                    .image_ref
                    .rsplit_once(':')
                    .map(|x| x.1.to_string())
                    .filter(|t| hydo_schedule::version_name_ok(t))
                    .unwrap_or_else(|| "current".into());
                l.push_str(&format!(
                    "    version: {}   # this image; U={}@<step>:<version> switches to another of versions: (MANIFEST.md \"Versions of a service and upgrades\")\n",
                    dumps_str(&own),
                    s.name
                ));
                l.push_str("    versions:\n");
                for v in &s.versions {
                    l.push_str(&format!("      - name: {}\n", dumps_str(&v.name)));
                    match &v.image {
                        Img::Two(a, b) => l.push_str(&format!(
                            "        image: {}\n",
                            flow_map(&[("x86_64", Y::s(a)), ("arm64", Y::s(b))])
                        )),
                        Img::One(a) => l.push_str(&format!("        image: {}\n", q_str(a))),
                    }
                    l.push_str(&format!("        image_ref: {}\n", q_str(&v.image_ref)));
                }
            }
            if let Some(e) = &s.entrypoint {
                l.push_str(&format!("    entrypoint: {}\n", flow_list(e)));
            }
            if let Some(c) = &s.cmd {
                l.push_str(&format!("    cmd: {}\n", flow_list(c)));
            }
            if !s.env.is_empty() {
                l.push_str("    env:\n");
                for (k, v) in &s.env {
                    l.push_str(&format!("      {k}: {}\n", dumps_str(v)));
                }
            }
            if let Some(f) = &s.env_file {
                l.push_str(&format!(
                    "    env_file: {}   # values kept out of this file (MANIFEST.md \"Values from a file\")\n",
                    dumps_str(f)
                ));
            }
            if let Some(w) = &s.workdir {
                l.push_str(&format!("    workdir: {}\n", dumps_str(w)));
            }
            if let Some(u) = &s.user {
                l.push_str(&format!("    user: {}\n", dumps_str(u)));
            }
            if let Some(p) = s.port {
                l.push_str(&format!("    port: {p}\n"));
            }
            if !s.noaddr {
                l.push_str(&format!("    addr: {}\n", s.addr));
            }
            if let Some((h, why)) = &s.hostname {
                // `hydo k8s` writes its manifest with this writer: the name is a Kubernetes one
                let why = match (&self.o.origin, *why) {
                    (Some(_), "its Compose name") => "its Kubernetes name",
                    (Some(_), "Compose's hostname:") => "its hostname:",
                    _ => why,
                };
                l.push_str(&format!(
                    "    hostname: {}   # its own host name, {why} (guest.service_hostnames)\n",
                    dumps_str(h)
                ));
            }
            if !s.depends_on.is_empty() {
                l.push_str(&format!("    depends_on: {}\n", flow_list(&s.depends_on)));
            }
            if s.start_started && self.o.origin.is_some() {
                l.push_str("    start_after: started   # no wait for the readiness of the services before it\n");
            } else if s.start_peer {
                l.push_str("    start_after: started   # a node of one cluster: they start together, 2 s apart, as under Docker\n");
            } else if s.start_started {
                l.push_str("    start_after: started   # Compose's service_started: no wait for readiness\n");
            }
            if let Some(st) = s.setup.as_ref().filter(|x| !x.is_empty()) {
                l.push_str(&format!("    setup: {}\n", dumps_str(st)));
            }
            l.push_str(&format!("    ready: {}\n", dumps_str(&s.ready)));
            if let Some(t) = s.ready_timeout.filter(|t| *t != 0) {
                l.push_str(&format!("    ready_timeout: {t}\n"));
            }
            // Milestone 437 (tentative number): a service that waits for another runs its
            // migrations at its first start, and in hydo every run starts from the image
            if !s.depends_on.is_empty() && s.ready != "true" && s.job.is_none() {
                l.push_str("    ready_while_output: 600   # the readiness check goes on, up to 600 s more, while its output grows (a first start's migrations)\n");
            }
            if s.recovery_false {
                l.push_str("    recovery: false\n");
            }
            if let Some(r) = &s.restart {
                l.push_str(&format!("    restart: {}\n", dumps_str(r)));
            }
            if !s.ulimits.is_empty() {
                let words: Vec<String> = s
                    .ulimits
                    .iter()
                    .map(|u| {
                        if u.soft == u.hard {
                            format!("{}: {}", u.name, u.hard)
                        } else {
                            format!("{}: {{soft: {}, hard: {}}}", u.name, u.soft, u.hard)
                        }
                    })
                    .collect();
                l.push_str(&format!(
                    "    ulimits: {{{}}}   # Compose's ulimits, set before the service starts\n",
                    words.join(", ")
                ));
            }
            if !s.sysctls.is_empty() {
                let words: Vec<String> = s
                    .sysctls
                    .iter()
                    .map(|x| {
                        let v =
                            if !x.value.is_empty() && x.value.bytes().all(|b| b.is_ascii_digit()) {
                                x.value.clone()
                            } else {
                                dumps_str(&x.value)
                            };
                        format!("{}: {v}", x.name)
                    })
                    .collect();
                l.push_str(&format!(
                    "    sysctls: {{{}}}   # Compose's sysctls, written before the services start\n",
                    words.join(", ")
                ));
            }
            if let Some(c) = s.pid_systemctl.as_ref().filter(|_| s.pid_namespace) {
                l.push_str(&format!("    pid_namespace: true   # its start runs `{c}`, which hands over to systemctl, and systemctl starts nothing unless the program is process 1: here, as under Docker, process 1 of a PID namespace of its own\n"));
            } else if s.pid_namespace {
                l.push_str("    pid_namespace: true   # the image starts s6-overlay's /init, which runs only as process 1: here, as under Docker, process 1 of a PID namespace of its own\n");
            }
            if s.job.is_some() {
                l.push_str("    job: true   # a one-shot job: never a fault target (MANIFEST.md \"One-shot jobs\")\n");
            }
            l.push_str("    mounts:\n");
            for m in &s.mounts {
                let mut d: Vec<(&str, Y)> = Vec::new();
                if let Some(x) = &m.src {
                    d.push(("src", Y::s(x)));
                }
                if m.tmpfs {
                    d.push(("tmpfs", Y::Bool(true)));
                }
                d.push(("dst", Y::s(&m.dst)));
                if m.copy_up {
                    d.push(("copy_up", Y::Bool(true)));
                }
                if m.owner_user {
                    d.push(("owner", Y::s("user")));
                }
                if let Some(x) = &m.size {
                    d.push(("size", Y::s(x)));
                }
                l.push_str(&format!("      - {}\n", flow_map(&d)));
            }
        }
        // x-hydo-groups (a converted document's replicas, M243): the members' hydo names
        let groups = as_list(self.doc.get("x-hydo-groups"));
        let mut gtext = String::new();
        for g in &groups {
            let members: Vec<String> = as_list(g.get("services"))
                .iter()
                .filter_map(|m| self.name_of(&pstr(m)).cloned())
                .collect();
            if members.len() < 2 {
                continue;
            }
            if let Some(d) = g.get("description").filter(|d| d.truthy()) {
                gtext.push_str(&comment(&pstr(d), 2));
            }
            gtext.push_str(&format!(
                "  - name: {}\n    services: {}\n    links: all\n",
                svc_name(&pstr(g.getn("name"))),
                flow_list(&members)
            ));
        }
        for (g, members) in self.role_groups() {
            gtext.push_str(&comment(
                &format!(
                    "{}: one image, one command, the nodes of one cluster; the explorer cuts the \
                     links between them",
                    and_words(&members)
                ),
                2,
            ));
            gtext.push_str(&format!(
                "  - name: {g}\n    services: {}\n    links: all\n",
                flow_list(&members)
            ));
        }
        if !gtext.is_empty() {
            l.push('\n');
            l.push_str(&comment("Groups of services for the fault tokens: K=<group>.majority@5+2, P=<group>.one@3+1,\nN=<group>@halves... (MANIFEST.md \"Groups of services and partitions\")", 0));
            l.push_str("groups:\n");
            l.push_str(&gtext);
        }
        if !provision.is_empty() {
            l.push('\n');
            l.push_str(&comment("Once, after every service is ready and before the snapshot every schedule starts from:\nthe one-shot jobs (Kubernetes Jobs and Helm's post-install hooks)", 0));
            l.push_str("provision: ");
            l.push_str(&block(&provision.join("\n"), 2));
        }
        let ex = self.write_target();
        let ex_port = match ex.port {
            Some(p) => p.to_string(),
            None => "80".into(),
        };
        l.push('\n');
        l.push_str(&comment(&format!(
            "TODO(workload): one step = one client operation against the system (an HTTP request, a\nquery), appended to $HYDO_ACKED only when the system acknowledged it. Faults are placed\nat step numbers. Each {} name resolves (e.g. {} -> {}); run tools inside\nan image with `hydo-oci <service> <command>`. Ask the onboard skill (/hydo:onboard) to write it.",
            if self.o.origin.is_some() { "Kubernetes Service and pod" } else { "Compose service" },
            ex.compose, ex.addr
        ), 0));
        l.push_str("workload:\n  steps: 20\n  run: ");
        l.push_str(&block(&format!(
            "i=$HYDO_FROM\nwhile [ $i -lt $HYDO_TO ]; do\n  # TODO: one operation with item $i against {} (port {}), with a client the image has;\n  #   only when the system confirmed it: echo $i >> $HYDO_ACKED\n  echo \"hydo-compose: TODO write the workload (hydo.yaml)\" > /dev/console; exit 1\n  i=$((i + 1))\ndone",
            ex.compose, ex_port
        ), 4));
        l.push_str("  timeout: 300\n\n");
        l.push_str(&comment("TODO(invariants): shell commands, exit 0 = holds, 1 = violated, 2 = cannot check now.\nTypical: every id in $HYDO_ACKED can be read back after the run (and after a power cut);\ntype: eventually for \"processed within N s\". `hydo guide invariant-patterns`", 0));
        l.push_str("invariants:\n  - id: todo.acked_operations_survive\n    msg: TODO every acknowledged operation is still there at the end\n    cmd: ");
        l.push_str(&block(
            "echo \"TODO: write the invariants (hydo.yaml)\"; exit 2",
            6,
        ));
        l.push_str("\nfaults: [kill, pause, network, oneway, cut, clock, disk]\n");
        l
    }

    /// The service the workload's placeholder names (Milestone 363): the one that takes the
    /// writes. It starts from the first service with a port. When other services with a port
    /// depend on that one, it is a database or a directory of the others, and the placeholder
    /// names the first of them that keeps data, else the first of them. Before, it named the
    /// first service with a port: NSQ's `nsqlookupd`, which only tells the clients where `nsqd`
    /// is (the 0.6.0 trial), and the database of an application that the Compose file lists
    /// first.
    fn write_target(&self) -> &Svc {
        let port = |s: &Svc| s.port.is_some_and(|p| p != 0);
        let Some(first) = self.svcs.iter().find(|s| port(s)) else {
            return &self.svcs[0];
        };
        let users: Vec<&Svc> = self
            .svcs
            .iter()
            .filter(|s| s.job.is_none() && port(s) && s.depends_on.contains(&first.name))
            .collect();
        users
            .iter()
            .find(|s| s.keeps_data)
            .or(users.first())
            .copied()
            .unwrap_or(first)
    }

    /// fetch-images.sh: copy the images by digest into the images directory with
    /// `hydo-fetch-image` (M107; before that, skopeo). Every copy is a `docker save` archive at the
    /// path the manifest names (the arm64 one keeps its `-arm64-oci` name, so the manifest and
    /// the image bytes stay the same; hydo-build reads either form by its content). An image that
    /// was not resolved to a digest (--no-resolve) is fetched by its tag, which can change.
    pub fn fetch_script(&self) -> String {
        let idir = self
            .o
            .images_dir
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "images".into());
        let mut l: Vec<String> = vec![
            "#!/bin/sh".into(),
            format!(
                "# Fetch the images of {} by digest into {}/ (generated by {}; hydo-build",
                match &self.o.origin {
                    Some(o) => o.title.clone(),
                    None => hydo_manifest::py::basename(&self.cpath),
                },
                idir,
                match &self.o.origin {
                    Some(o) => o.tool.as_str(),
                    None => "hydo compose",
                }
            ),
            "# never pulls). Needs hydo-fetch-image (it comes with hydo) and network access, once.".into(),
            "# It fetches the images this machine builds: x86_64 on Linux, arm64 on a Mac. Name".into(),
            "# x86_64, arm64 or all as the argument to choose (sh fetch-images.sh all).".into(),
            "set -eu".into(),
            "cd \"$(dirname \"$0\")\"".into(),
            "A=${1:-}".into(),
            "[ -n \"$A\" ] || case \"$(uname -s)\" in Darwin) A=arm64;; *) A=x86_64;; esac".into(),
            "case \"$A\" in x86_64|arm64|all) ;; *) echo \"fetch-images.sh: x86_64, arm64 or all (got $A)\" >&2; exit 2;; esac".into(),
            "F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}".into(),
            "[ -n \"$F\" ] || { echo \"fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)\" >&2; exit 1; }".into(),
            format!("mkdir -p {}", shlex::quote(&idir)),
        ];
        let mut done: Vec<(&'static str, String)> = Vec::new();
        let mut local: Vec<String> = Vec::new();
        let mut saved: Vec<String> = Vec::new();
        let lock_rel = || {
            shlex::quote(&relpath(
                &hydo_manifest::py::abspath(&self.lock_path),
                &self.odir,
            ))
        };
        for s in &self.svcs {
            let info = &s.info;
            if let (true, Img::Two(x86, arm)) = (s.from_docker, &s.image) {
                // saved from the local Docker (--from-docker, Milestone 320): `hydo-fetch-image
                // docker` saves the file of each architecture that is missing and checks it
                // against the lock's pin
                if saved.contains(x86) {
                    continue;
                }
                saved.push(x86.clone());
                let lock = lock_rel();
                let rf = shlex::quote(&pstr(info.getn("ref")));
                l.push(format!(
                    "# {} is saved from the local Docker (hydo compose --from-docker): docker save,",
                    pstr(info.getn("ref"))
                ));
                l.push(format!(
                    "# checked against the pin in {lock} (HYDO_DOCKER=<cli> names another Docker CLI;"
                ));
                l.push(
                    "# HYDO_ACCEPT_REBUILD=1 takes a save of other bytes and re-pins it). A file that is".into(),
                );
                l.push(
                    "# there is saved again when the local Docker's image under the name changed."
                        .into(),
                );
                for (arch, other, path) in [("x86_64", "arm64", x86), ("arm64", "x86_64", arm)] {
                    l.push(format!(
                        "[ \"$A\" = {other} ] || \"$F\" docker --docker \"${{HYDO_DOCKER:-}}\" --accept \"${{HYDO_ACCEPT_REBUILD:-0}}\" {arch} {} {lock} {rf} || SAVED=1",
                        shlex::quote(path),
                    ));
                }
                continue;
            }
            if let (Some(b), Img::Two(x86, arm)) = (&s.build, &s.image) {
                // built locally (M214): `hydo-fetch-image build` builds the file of each
                // architecture that is missing and checks it against the lock's pin; the script
                // goes on with the other images and stops at the end when one could not be made
                if local.contains(x86) {
                    continue;
                }
                local.push(x86.clone());
                let lock = shlex::quote(&relpath(
                    &hydo_manifest::py::abspath(&self.lock_path),
                    &self.odir,
                ));
                let rf = shlex::quote(&pstr(info.getn("ref")));
                let t = shlex::quote(&s.image_ref);
                l.push(format!(
                    "# {} is built locally (build:): docker build with Compose's build settings, then",
                    s.image_ref
                ));
                l.push(format!(
                    "# docker save, checked against the pin in {lock} (HYDO_DOCKER=<cli> names"
                ));
                l.push(
                    "# another Docker CLI; HYDO_ACCEPT_REBUILD=1 takes a build of other bytes and re-pins it)."
                        .into(),
                );
                // Milestone 488 (tentative number): a file that is there is built again too, and
                // kept when Docker's cache gives the same image
                l.push(
                    "# A file that is there is built again and kept when the build gives the same image."
                        .into(),
                );
                for (arch, other, path) in [("x86_64", "arm64", x86), ("arm64", "x86_64", arm)] {
                    l.push(format!(
                        "[ \"$A\" = {other} ] || \"$F\" build --docker \"${{HYDO_DOCKER:-}}\" --accept \"${{HYDO_ACCEPT_REBUILD:-0}}\" {arch} {} {t} {lock} {rf} -- {} || LOCAL=1",
                        shlex::quote(path),
                        localbuild::quoted(b)
                    ));
                }
                continue;
            }
            plain_fetch(&mut l, &mut done, info, &s.image, &s.image_ref);
        }
        // Milestone 392: the images of the services' other versions (--upgrade-to)
        for s in &self.svcs {
            for v in &s.versions {
                plain_fetch(&mut l, &mut done, &v.info, &v.image, &v.image_ref);
            }
        }
        done.sort();
        if !local.is_empty() {
            l.push("[ -z \"${LOCAL:-}\" ] || { echo \"fetch-images.sh: an image built locally is missing or changed (above)\" >&2; exit 1; }".into());
        }
        if !saved.is_empty() {
            l.push("[ -z \"${SAVED:-}\" ] || { echo \"fetch-images.sh: an image saved from the local Docker is missing or changed (above)\" >&2; exit 1; }".into());
        }
        if done.is_empty() {
            return l.join("\n") + "\n";
        }
        for (arch, other) in [("x86_64", "arm64"), ("arm64", "x86_64")] {
            let ps: Vec<String> = done
                .iter()
                .filter(|(a, _)| *a == arch)
                .map(|(_, p)| shlex::quote(p))
                .collect();
            if !ps.is_empty() {
                l.push(format!("[ \"$A\" = {other} ] || ls -ld {}", ps.join(" ")));
            }
        }
        l.join("\n") + "\n"
    }

    /// The lock file's text (`json.dump(..., indent=1, sort_keys=True)` and a newline).
    pub fn lock_text(&self) -> String {
        let v = Y::Map(vec![
            (
                Y::s("generated_by"),
                Y::s(match &self.o.origin {
                    Some(o) => o.tool.as_str(),
                    None => GENERATED_BY,
                }),
            ),
            (Y::s("images"), self.lock.clone()),
        ]);
        pyval::dumps_indent1_sorted(&v) + "\n"
    }
}

/// The lines of fetch-images.sh that fetch one published image by its digests (an image
/// service's own, or one of its versions': Milestone 392); `done` holds the paths fetched.
fn plain_fetch(
    l: &mut Vec<String>,
    done: &mut Vec<(&'static str, String)>,
    info: &Y,
    image: &Img,
    image_ref: &str,
) {
    let mut img: Vec<(&str, &String)> = match image {
        Img::One(a) => vec![("x86_64", a)],
        Img::Two(a, b) => vec![("x86_64", a), ("arm64", b)],
    };
    img.sort();
    let plat = info.getn("platforms");
    for (arch, path) in img {
        if done.iter().any(|(_, p)| p == path) {
            continue;
        }
        let a = if arch == "x86_64" { "amd64" } else { "arm64" };
        let other = if arch == "x86_64" { "arm64" } else { "x86_64" };
        let pd = plat.get(a).map(|p| p.getn("digest"));
        let other_a = if a == "amd64" { "arm64" } else { "amd64" };
        if pd.is_none() && plat.get(other_a).is_some_and(|p| p.truthy()) {
            // a pinned image without this architecture (only an arm64 build): the
            // machine of that architecture cannot run it, so say so instead of
            // fetching the tag
            l.push(format!(
                "[ \"$A\" = {other} ] || {{ echo {} >&2; exit 1; }}",
                shlex::quote(&format!(
                    "fetch-images.sh: {} has no linux/{a} build, so it does not run on this machine",
                    pstr(info.getn("ref"))
                ))
            ));
            continue;
        }
        done.push((arch, path.clone()));
        let repo = format!(
            "{}/{}",
            pstr(info.getn("registry")),
            pstr(info.getn("repo"))
        );
        let what = match pd.filter(|d| d.truthy()) {
            Some(d) => pstr(d),
            None => {
                let t = info.getn("tag");
                let t = if t.truthy() { pstr(t) } else { "latest".into() };
                l.push(format!("# NOT pinned: docker://{repo}:{t}"));
                format!("linux/{a}")
            }
        };
        let test = if arch == "x86_64" { "-f" } else { "-e" };
        l.push(format!(
            "[ \"$A\" = {other} ] || [ {test} {} ] || \"$F\" {} {} {} {}",
            shlex::quote(path),
            shlex::quote(&repo),
            shlex::quote(&what),
            shlex::quote(image_ref),
            shlex::quote(path),
        ));
    }
}

fn set_kv(out: &mut Vec<(String, String)>, k: String, v: String) {
    if let Some(e) = out.iter_mut().find(|(x, _)| *x == k) {
        e.1 = v;
    } else {
        out.push((k, v));
    }
}

// ---------------------------------------------------------------- the command

/// The exit status of a stop of `hydo compose`, `hydo k8s` and `hydo fake` (an input that cannot
/// be read or imported, a file that cannot be written, a merge with conflicts): 2, hydo's status
/// for "could not do what was asked" (`hydo guide workflow`, "Exit statuses"). These commands
/// check nothing, so they never return 1, the status of a failed check. Before Milestone 532
/// the library returned 1 and only the `hydo` command turned it into 2, so a program that called
/// the library read 1. `hydo` and `hydo-compose` set 1 here for `HYDO_STOP_STATUS=1`, the status
/// before hydo 0.15.0.
pub static STOP_STATUS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(2);

/// [`STOP_STATUS`].
pub(crate) fn stop_status() -> i32 {
    STOP_STATUS.load(std::sync::atomic::Ordering::Relaxed)
}

/// `hydo-compose <docker-compose.yaml> [options]` (and `hydo compose`): the exit status.
pub fn main(argv: &[String]) -> i32 {
    let mut reg = registry::Http::new();
    main_with(argv, &mut reg)
}

/// [`main`] with a given registry (the tests replay recorded registry answers).
pub fn main_with(a: &[String], reg: &mut dyn registry::Registry) -> i32 {
    main_with_clock(a, reg, None)
}

/// [`main`] with the `guest.clock_start` to write (`HYDO_INIT_CLOCK_START`, which a program's
/// `main` reads; None: today at 00:00 UTC).
pub fn main_clock(argv: &[String], clock_start: Option<i64>) -> i32 {
    let mut reg = registry::Http::new();
    main_with_clock(argv, &mut reg, clock_start)
}

/// [`main_with`] with the `guest.clock_start` to write.
pub fn main_with_clock(
    a: &[String],
    reg: &mut dyn registry::Registry,
    clock_start: Option<i64>,
) -> i32 {
    if a.is_empty() || a[0] == "-h" || a[0] == "--help" {
        println!("{USAGE}");
        return if a.is_empty() { 2 } else { 0 };
    }
    let mut o = Opts {
        clock_start,
        ..Opts::default()
    };
    let mut out: Option<String> = None;
    let mut path: Option<String> = None;
    let mut i = 0;
    while i < a.len() {
        let x = a[i].as_str();
        if matches!(
            x,
            "--out"
                | "-o"
                | "--name"
                | "--images-dir"
                | "--lock"
                | "--env-file"
                | "--profile"
                | "--network"
                | "--docker"
                | "--upgrade-to"
                | "--base"
        ) {
            if i + 1 >= a.len() {
                eprintln!("hydo-compose: {x} needs a value");
                return 2;
            }
            let v = a[i + 1].clone();
            match x {
                "--out" | "-o" => out = Some(v),
                "--env-file" => o.env_files.push(v),
                "--profile" => o.profiles.push(v),
                "--name" => o.name = Some(v),
                "--images-dir" => o.images_dir = Some(v),
                "--lock" => o.lock = Some(v),
                "--docker" => o.docker = Some(v),
                "--base" => o.base = Some(v),
                "--upgrade-to" => match v.split_once('=') {
                    Some((a, b)) if !a.is_empty() && !b.is_empty() => {
                        o.upgrade_to.push((a.to_string(), b.to_string()))
                    }
                    _ => {
                        eprintln!("hydo-compose: --upgrade-to <service>=<image>, such as web=vikunja/vikunja:2.8.0");
                        return 2;
                    }
                },
                _ => o.network = Some(v),
            }
            i += 2;
        } else if x == "--use-env" {
            o.use_env = true;
            i += 1;
        } else if x == "--no-resolve" {
            o.no_resolve = true;
            i += 1;
        } else if x == "--no-addr" {
            o.no_addr = true;
            i += 1;
        } else if x == "--no-build" {
            o.no_build = true;
            i += 1;
        } else if x == "--from-docker" {
            o.from_docker = true;
            i += 1;
        } else if x == "--replace" {
            o.replace = true;
            i += 1;
        } else if x.starts_with('-') {
            eprintln!("hydo-compose: unknown option {x}");
            return 2;
        } else if path.is_none() {
            path = Some(x.to_string());
            i += 1;
        } else {
            eprintln!("hydo-compose: one Compose file only");
            return 2;
        }
    }
    let Some(path) = path else {
        println!("{USAGE}");
        return 2;
    };
    if !matches!(
        o.network.as_deref().unwrap_or("bridge"),
        "bridge" | "loopback"
    ) {
        eprintln!("hydo-compose: --network bridge or loopback");
        return 2;
    }
    let out = match out.filter(|x| !x.is_empty()) {
        Some(x) => x,
        None => join(
            &hydo_manifest::py::dirname(&hydo_manifest::py::abspath(&path)),
            "hydo.yaml",
        ),
    };
    let mut imp = Importer::new(&path, &out, o, reg);
    let text = match imp.run() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("hydo-compose: {e}");
            return stop_status();
        }
    };
    write_outputs(&mut imp, &text, &out, "hydo-compose")
}

/// Check the generated manifest, write it, fetch-images.sh and the lock file, and print the start
/// order, the warnings and the next step, each line led by `p` (`hydo-compose`, `hydo k8s`).
pub(crate) fn write_outputs(imp: &mut Importer, text: &str, out: &str, p: &str) -> i32 {
    // the output must be what hydo-build reads
    let check = hydo_manifest::yaml::parse_yaml(text, "hydo.yaml").and_then(|mut m| {
        hydo_manifest::validate_data(&mut m)?;
        hydo_manifest::service_order(&m["services"])
    });
    let order = match check {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{p}: internal error, the generated manifest is not valid: {e}");
            return 3;
        }
    };
    let oabs = hydo_manifest::py::abspath(out);
    let odir = hydo_manifest::py::dirname(&oabs);
    // Milestone 483: an earlier import's manifest keeps the person's edits
    let settled = match settle(&imp.o, text, out, p) {
        Ok(x) => x,
        Err(rc) => return rc,
    };
    if let Err(e) = std::fs::create_dir_all(&odir) {
        eprintln!("{p}: {}", ComposeError::os(e, &odir));
        return stop_status();
    }
    if let Some((from, to)) = &settled.backup {
        if let Err(e) = std::fs::write(to, from) {
            eprintln!("{p}: {}", ComposeError::os(e, to));
            return stop_status();
        }
    }
    if let Err(e) = std::fs::write(out, &settled.text) {
        eprintln!("{p}: {}", ComposeError::os(e, out));
        return stop_status();
    }
    let record = record_path(out);
    if let Err(e) = std::fs::write(&record, text) {
        eprintln!("{p}: {}", ComposeError::os(e, &record));
        return stop_status();
    }
    let fs = join(&odir, "fetch-images.sh");
    if let Err(e) = std::fs::write(&fs, imp.fetch_script()) {
        eprintln!("{p}: {}", ComposeError::os(e, &fs));
        return stop_status();
    }
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&fs, std::fs::Permissions::from_mode(0o755));
    }
    if imp.lock_dirty {
        if let Err(e) = std::fs::write(imp.lock_path(), imp.lock_text()) {
            eprintln!("{p}: {}", ComposeError::os(e, imp.lock_path()));
            return stop_status();
        }
    }
    for l in imp.start_lines(&order) {
        eprintln!("{p}: {l}");
    }
    for l in imp.group_lines() {
        eprintln!("{p}: {l}");
    }
    for n in imp.notes.iter().filter(|n| n.starts_with(RENAMED)) {
        eprintln!("{p}: {n}");
    }
    for (_, t) in &imp.w.list {
        eprintln!("{p}: warning: {t}");
    }
    if let Ok(mut m) = MADE_UP.lock() {
        *m = imp.interp.made.clone();
    }
    eprintln!(
        "{p}: wrote {out} ({} services, {} warnings), {fs}{}",
        imp.services(),
        imp.w.list.len(),
        if imp.lock_dirty {
            format!(", {}", imp.lock_path())
        } else {
            String::new()
        }
    );
    for l in &settled.lines {
        eprintln!("{p}: {l}");
    }
    if settled.rc != 0 {
        return settled.rc;
    }
    if !settled.merged && !NO_NEXT_LINE.load(std::sync::atomic::Ordering::Relaxed) {
        eprintln!(
            "{p}: next: sh {fs}; then delete workload.run and the TODO invariant in {out} \
             (keep workload.steps and workload.timeout) and write the test as commands in \
             hydo/workload/ and hydo/checks/, or a test: section (hydo guide workflow)"
        );
    }
    0
}

/// The record of the last import, beside the manifest (Milestone 483): `.<name>.generated`, the
/// manifest exactly as the import wrote it. The next import merges against it.
pub fn record_path(out: &str) -> String {
    let oabs = hydo_manifest::py::abspath(out);
    join(
        &hydo_manifest::py::dirname(&oabs),
        &format!(".{}.generated", hydo_manifest::py::basename(&oabs)),
    )
}

/// What [`write_outputs`] writes as the manifest, and what it says.
struct Settled {
    text: String,
    /// The earlier file's text and where it is kept.
    backup: Option<(String, String)>,
    lines: Vec<String>,
    /// The file was merged with an earlier import's (no "next:" line).
    merged: bool,
    rc: i32,
}

/// Whether a manifest is the skeleton of `hydo init` with no service yet: an import replaces it,
/// as it did before Milestone 483.
fn init_skeleton(text: &str) -> bool {
    let first = text.lines().next().unwrap_or("");
    if !(first.starts_with("# hydo plan for ") && first.contains("written by `hydo init`")) {
        return false;
    }
    match hydo_manifest::yaml::parse_yaml(text, "hydo.yaml") {
        Ok(m) => match m.get("services") {
            None | Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::Array(a)) => a.is_empty(),
            _ => false,
        },
        Err(_) => false,
    }
}

/// Decide the manifest's new text (Milestone 483). No file yet: the import. A file: merged with
/// the import, against the record of the import that wrote it (or `--base`). A file without a
/// record is not overwritten, unless it is `hydo init`'s skeleton or `--replace` is given.
fn settle(o: &Opts, text: &str, out: &str, p: &str) -> Result<Settled, i32> {
    let mut s = Settled {
        text: text.to_string(),
        backup: None,
        lines: Vec::new(),
        merged: false,
        rc: 0,
    };
    let cur = match std::fs::read_to_string(out) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(s),
        Err(e) => {
            eprintln!("{p}: {}", ComposeError::os(e, out));
            return Err(stop_status());
        }
    };
    let name = hydo_manifest::py::basename(out);
    let keep_as = format!("{out}.before-import");
    if o.replace {
        if cur != text {
            s.lines.push(format!(
                "replaced {out} (--replace); the earlier file is kept as {keep_as}"
            ));
            s.backup = Some((cur, keep_as));
        }
        return Ok(s);
    }
    if reimport::has_conflict_markers(&cur) {
        eprintln!(
            "{p}: {out} still holds conflicts of the last import (lines that start with <<<<<<<): \
             in each, keep your version or the import's, delete the <<<<<<<, ======= and >>>>>>> \
             lines, and run the import again"
        );
        return Err(stop_status());
    }
    let record = record_path(out);
    let base = match &o.base {
        Some(b) => match std::fs::read_to_string(b) {
            Ok(x) => Some(x),
            Err(e) => {
                eprintln!("{p}: --base: {}", ComposeError::os(e, b));
                return Err(stop_status());
            }
        },
        None => std::fs::read_to_string(&record).ok(),
    };
    if cur == text {
        return Ok(s);
    }
    let Some(base) = base else {
        if init_skeleton(&cur) {
            s.lines.push(format!(
                "replaced the skeleton that hydo init wrote; it is kept as {keep_as}"
            ));
            s.backup = Some((cur, keep_as));
            return Ok(s);
        }
        eprintln!(
            "{p}: {out} exists and was not written by this import: {} is missing, the copy of \
             what the import wrote last (an import by hydo 0.13 or older, or a file written by \
             hand), so hydo cannot tell your edits from the import's lines. Nothing is written.",
            hydo_manifest::py::basename(&record)
        );
        eprintln!(
            "{p}: to keep your edits, name the file that the earlier import wrote with --base \
             FILE, for example from git: git show <commit>:<path of {name}> > /tmp/base.yaml; \
             --replace writes the new import and keeps the earlier file as {keep_as}"
        );
        return Err(stop_status());
    };
    s.merged = true;
    let labels = reimport::Labels {
        ours: format!("your {name}"),
        theirs: format!("the new import ({p})"),
    };
    let (merged, rep) = reimport::merge(&base, &cur, text, &labels);
    s.text = merged;
    let list = |v: &[(String, String)]| {
        v.iter()
            .map(|(w, x)| format!("{w} {x}"))
            .collect::<Vec<_>>()
            .join("; ")
    };
    if rep.kept.is_empty() && rep.comments_kept == 0 && rep.conflicts.is_empty() {
        s.lines.push(format!(
            "{out}: no edits of yours since the last import; it is the new import"
        ));
    }
    if !rep.kept.is_empty() {
        s.lines.push(format!(
            "kept your edits of {out} ({}): {}",
            rep.kept.len(),
            list(&rep.kept)
        ));
    }
    if rep.comments_kept > 0 {
        s.lines.push(format!(
            "kept your comments in {} where the import's comments changed too \
             (the import's are in {})",
            if rep.comments_kept == 1 {
                "1 place".to_string()
            } else {
                format!("{} places", rep.comments_kept)
            },
            hydo_manifest::py::basename(&record)
        ));
    }
    if !rep.applied.is_empty() {
        s.lines.push(format!(
            "took the import's changes ({}): {}",
            rep.applied.len(),
            list(&rep.applied)
        ));
    }
    for (path, why) in &rep.conflicts {
        s.lines.push(format!("CONFLICT {path}: {why}"));
    }
    if !rep.conflicts.is_empty() {
        s.lines.push(format!(
            "{} in {out}: each holds your version above its ======= line and the \
             import's below. Keep one (or join them), delete the <<<<<<<, ======= and >>>>>>> \
             lines, then check with: hydo build {out} --check",
            if rep.conflicts.len() == 1 {
                "1 conflict".to_string()
            } else {
                format!("{} conflicts", rep.conflicts.len())
            }
        ));
        s.rc = stop_status();
        return Ok(s);
    }
    // the check of the data alone; a manifest whose test: section fills workload.run at load
    // fails it before the merge too, and is only read
    let check = |t: &str| {
        hydo_manifest::yaml::parse_yaml(t, "hydo.yaml").and_then(|mut m| {
            if hydo_manifest::yaml::parse_yaml(&cur, "hydo.yaml")
                .and_then(|mut c| hydo_manifest::validate_data(&mut c))
                .is_ok()
            {
                hydo_manifest::validate_data(&mut m)?;
            }
            Ok(())
        })
    };
    if let Err(e) = check(&s.text) {
        s.lines.push(format!(
            "the merged {out} does not pass the check: {e}; fix it by hand, then: hydo build {out} --check"
        ));
        s.rc = stop_status();
    }
    Ok(s)
}

/// Set by `hydo onboard`, which prints one list of next steps itself (0.3.4's docs review: a
/// reader got two lists that disagreed).
pub static NO_NEXT_LINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Milestone 543 (tentative number): the values that the last import made up for variables that
/// nothing sets (each name, its value and why), for `hydo onboard`'s line about them.
pub static MADE_UP: std::sync::Mutex<Vec<(String, String, String)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
mod tests {
    use super::*;

    /// The header's commands name the output's folder as `--out` gave it (0.3.1): from a
    /// repository's root `--out hydo/hydo.yaml` gives `hydo build hydo/hydo.yaml`; an absolute or
    /// upward `--out` keeps the bare name, so no machine path goes into the file.
    #[test]
    fn group_names_from_images() {
        assert_eq!(
            group_name_of_image("ghcr.io/microsoft/garnet:2.2.14"),
            "garnet"
        );
        assert_eq!(group_name_of_image("rabbitmq:4.2-management"), "rabbitmq");
        assert_eq!(group_name_of_image("rqlite/rqlite@sha256:ab"), "rqlite");
        assert_eq!(group_name_of_image("./build/My-Node.tar"), "my_node_tar");
        assert_eq!(group_name_of_image("3fs"), "g_3fs");
        assert_eq!(group_name_of_image(""), "nodes");
    }

    #[test]
    fn header_commands_name_the_output_folder() {
        assert_eq!(in_out_dir("hydo/hydo.yaml", "hydo.yaml"), "hydo/hydo.yaml");
        assert_eq!(
            in_out_dir("hydo/hydo.yaml", "fetch-images.sh"),
            "hydo/fetch-images.sh"
        );
        assert_eq!(in_out_dir("hydo.yaml", "hydo.yaml"), "hydo.yaml");
        assert_eq!(in_out_dir("./hydo.yaml", "hydo.yaml"), "hydo.yaml");
        assert_eq!(in_out_dir("/abs/x/hydo.yaml", "hydo.yaml"), "hydo.yaml");
        assert_eq!(in_out_dir("../x/hydo.yaml", "hydo.yaml"), "hydo.yaml");
    }

    /// Milestone 443 (tentative number): an image that starts s6-overlay's /init (Karakeep's,
    /// with no S6_ variable) or sets S6_ variables (linuxserver.io's) gets pid_namespace: true,
    /// unless the Compose file's entrypoint starts something else.
    #[test]
    fn s6_overlay_images_are_found() {
        let cfg = |ent: &[&str], env: &[&str]| {
            Y::Map(vec![
                (
                    Y::s("Entrypoint"),
                    Y::Seq(ent.iter().map(|e| Y::s(e)).collect()),
                ),
                (Y::s("Env"), Y::Seq(env.iter().map(|e| Y::s(e)).collect())),
            ])
        };
        let karakeep = cfg(&["/init"], &["PATH=/usr/bin", "PORT=3000"]);
        let lsio = cfg(&["/init"], &["HOME=/config", "S6_VERBOSITY=1"]);
        let lsio_other = cfg(&["/docker-entrypoint.sh"], &["S6_VERBOSITY=1"]);
        let redis = cfg(&["docker-entrypoint.sh"], &["PATH=/usr/bin"]);
        assert!(starts_s6_overlay(&karakeep, None));
        assert!(starts_s6_overlay(&lsio, None));
        assert!(starts_s6_overlay(&lsio_other, None));
        assert!(!starts_s6_overlay(&redis, None));
        let sh = vec!["/bin/sh".to_string(), "-c".into(), "node server.js".into()];
        assert!(!starts_s6_overlay(&karakeep, Some(&sh)));
        assert!(!starts_s6_overlay(&lsio, Some(&sh)));
        assert!(starts_s6_overlay(&redis, Some(&["/init".to_string()])));
        assert!(!starts_s6_overlay(&Y::Map(vec![]), None));
    }

    /// Milestone 558 (tentative number): the note of the renamed services, and a renamed
    /// service's name in a message.
    #[test]
    fn renamed_services_are_listed() {
        let n = |v: &[(&str, &str)]| {
            v.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(renamed_note(&n(&[("db", "db"), ("api", "api")])), None);
        assert_eq!(
            renamed_note(&n(&[("api", "api"), ("api-worker", "api_worker"), ("Web.1", "web_1")])).unwrap(),
            "renamed 2 services, because a hydo service name has only lowercase letters, digits and `_`: api_worker (Compose: api-worker), web_1 (Compose: Web.1). Fault tokens (K=api_worker@3+1), hydo's messages and the test's commands use the hydo name; the Compose name still resolves through /etc/hosts"
        );
        assert_eq!(
            shown_name("api_worker", "api-worker"),
            "api_worker (Compose: api-worker)"
        );
        assert_eq!(shown_name("db", "db"), "db");
        assert_eq!(shown_name("", "left-out"), "left-out");
    }

    /// Milestone 558 (tentative number): a start that hands over to systemctl, from the Compose
    /// file's command or the image's own, as Docker puts them together.
    #[test]
    fn starts_through_systemctl_are_found() {
        let cfg = |ent: &[&str], cmd: &[&str]| {
            Y::Map(vec![
                (
                    Y::s("Entrypoint"),
                    Y::Seq(ent.iter().map(|e| Y::s(e)).collect()),
                ),
                (Y::s("Cmd"), Y::Seq(cmd.iter().map(|e| Y::s(e)).collect())),
            ])
        };
        let w = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let own = cfg(
            &[],
            &[
                "/bin/sh",
                "-c",
                "service apache2 start && tail -f /dev/null",
            ],
        );
        assert_eq!(
            systemctl_start_of(&own, None, None).as_deref(),
            Some("service apache2 start")
        );
        // a Compose entrypoint drops the image's Cmd; a Compose command takes its place
        assert_eq!(
            systemctl_start_of(&own, Some(&w(&["/start.sh"])), None),
            None
        );
        let script = cfg(
            &["/usr/local/bin/qloapps_entrypoint.sh"],
            &["tail", "-f", "/dev/null"],
        );
        assert_eq!(systemctl_start_of(&script, None, None), None);
        let c = w(&[
            "bash",
            "-c",
            "/etc/init.d/mysql start; exec apache2-foreground",
        ]);
        assert_eq!(
            systemctl_start_of(&script, Some(&[]), Some(&c)).as_deref(),
            Some("/etc/init.d/mysql start")
        );
        assert_eq!(systemctl_start_of(&Y::Map(vec![]), None, None), None);
    }

    /// Milestone 435: MongoDB 5.0 and later need AVX.
    #[test]
    fn mongodb_versions_that_need_avx() {
        let v = |b: &str, t: Option<&str>| mongo_avx(b, t);
        assert_eq!(
            v("mongodb-community-server", Some("8.2-ubi8")).as_deref(),
            Some("8.2-ubi8")
        );
        assert_eq!(v("mongo", Some("5.0.31")).as_deref(), Some("5.0.31"));
        assert_eq!(v("mongo", None).as_deref(), Some("latest"));
        assert_eq!(v("mongo", Some("4.4.29")), None);
        assert_eq!(v("mongo-express", Some("1.0")), None);
        assert_eq!(v("postgres", Some("16")), None);
    }

    #[test]
    fn refs() {
        assert_eq!(
            parse_ref("redis:7.2.4"),
            (
                "docker.io".into(),
                "library/redis".into(),
                Some("7.2.4".into()),
                None
            )
        );
        assert_eq!(
            parse_ref("localhost:5000/x/y"),
            (
                "localhost:5000".into(),
                "x/y".into(),
                Some("latest".into()),
                None
            )
        );
        assert_eq!(short_name("ghcr.io", "a/b"), "ghcr.io/a/b");
        assert_eq!(
            file_stem("docker.io", "library/redis", Some("7.2.4"), None).unwrap(),
            "redis-7.2.4"
        );
    }

    #[test]
    fn quoting() {
        assert_eq!(q_str("abc"), "abc");
        assert_eq!(q_str("yes"), "\"yes\"");
        assert_eq!(q_str("123"), "\"123\"");
        assert_eq!(q_str("a b"), "\"a b\"");
        assert_eq!(duration_s(Some(&Y::s("1m30s")), 0).unwrap(), 90);
        assert_eq!(duration_s(Some(&Y::s("500ms")), 0).unwrap(), 1);
        assert_eq!(duration_s(Some(&Y::s("2.5s")), 0).unwrap(), 2);
        assert_eq!(mem_mib(Some(&Y::s("1g"))).unwrap(), Some(1024));
        assert_eq!(mem_mib(Some(&Y::s("512MiB"))).unwrap(), Some(512));
    }

    #[test]
    fn named_volumes_on_data() {
        let m = |t: &str, s: &str, d: &str| {
            Y::Map(vec![
                (Y::s("type"), Y::s(t)),
                (Y::s("source"), Y::s(s)),
                (Y::s("target"), Y::s(d)),
            ])
        };
        assert_eq!(
            named_volume_on_data(&Y::s("n1-data:/data")),
            Some("n1-data".into())
        );
        assert_eq!(
            named_volume_on_data(&Y::s("n1 data:/data/:rw")),
            Some("n1_data".into())
        );
        assert_eq!(
            named_volume_on_data(&m("volume", "v", "/data")),
            Some("v".into())
        );
        assert_eq!(named_volume_on_data(&Y::s("/data")), None); // anonymous
        assert_eq!(named_volume_on_data(&Y::s("./d:/data")), None); // a bind mount
        assert_eq!(named_volume_on_data(&Y::s("v:/data/x")), None);
        assert_eq!(named_volume_on_data(&m("bind", "./d", "/data")), None);
        assert_eq!(named_volume_on_data(&m("volume", "", "/data")), None);
    }
}
