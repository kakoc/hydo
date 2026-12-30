//! hydo-build's `apply_params`, `validate` (with `validate_network`, `validate_addr`,
//! `validate_checks`, `validate_world`, `validate_errors`), `check_ram_arch` and `service_order`,
//! ported with the same acceptance, the same messages and the same changes to the data.

use serde_json::{Map, Value};

use crate::messages;
use crate::py::{
    self, crash, d, eq, get, has, in_strs, index, is_int, is_plain_int, repr, repr_str, str_of,
    truthy,
};
use crate::pyre;
use crate::rx;
use crate::ManifestError;

pub type R<T> = Result<T, ManifestError>;

pub fn err(msg: impl Into<String>) -> ManifestError {
    ManifestError {
        message: msg.into(),
    }
}

pub const NAME_RE: &str = r"[a-z][a-z0-9_]*";
pub const KNOWN_TOP: &[&str] = &[
    "name",
    "description",
    "guest",
    "root",
    "data",
    "env",
    "shell",
    "services",
    "provision",
    "workload",
    "knobs",
    "invariants",
    "faults",
    "freeze_match",
    "image",
    "params",
    "fakes",
    "proxies",
    "buggify",
    "test",
    "format",
    "hydo_version",
    "checks",
    "network",
    "errors",
    "groups",
    "steer",
    "clock_points",
    "perf",
    "contracts",
    "emulators",
    "browser",
    "configs",
    "client",
];
/// The keys of a `groups:` entry (Milestone 195).
pub const KNOWN_GROUP: &[&str] = &[
    "name",
    "services",
    "primary",
    "restart",
    "links",
    "remove",
    "add",
    "description",
];
pub const KNOWN_SVC: &[&str] = &[
    "name",
    "cmd",
    "setup",
    "ready",
    "ready_timeout",
    "ready_while_output",
    "port",
    "depends_on",
    "recovery",
    "description",
    "addr",
    "errors",
    "image",
    "image_ref",
    "entrypoint",
    "workdir",
    "user",
    "env",
    "env_file",
    "mounts",
    "restart",
    "restart_may_fail",
    "job",
    "writable",
    "drop",
    "storage",
    "start_after",
    "logs",
    "version",
    "versions",
    "compare",
    "clock",
    "own_parent",
    "pid_namespace",
    "ulimits",
    "sysctls",
    "aliases",
    "hostname",
];
/// The keys of a `services[].versions` entry (Milestone 238).
pub const KNOWN_VERSION: &[&str] = &["name", "cmd", "setup", "ready", "description"];
/// The keys of a version of an image service (Milestone 392): its own image and how it starts.
pub const KNOWN_VERSION_IMAGE: &[&str] = &["image", "image_ref", "entrypoint", "env"];
pub const KNOWN_INV: &[&str] = &[
    "id",
    "type",
    "msg",
    "cmd",
    "every",
    "final",
    "description",
    "within",
    "after",
    "poll",
];
pub const LIVE_ANCHORS: &[&str] = &["heal", "start", "commands"];
pub(crate) const KNOWN_WORKLOAD: &[&str] = &[
    "kind",
    "steps",
    "run",
    "retry",
    "process",
    "timeout",
    "description",
];
/// `guest.kernel` (Milestone 256): the guest kernel variants (`hydo_image::kernels::VARIANTS`).
pub const KERNEL_VARIANTS: &[&str] = &["containers"];
/// `guest.root` (Milestone 284): where an arm64 image keeps its root file system.
pub const ROOT_PLACES: &[&str] = &["memory", "disk"];
/// `workload.kind` (M205).
pub const WORKLOAD_KINDS: &[&str] = &["system", "test"];
pub(crate) const KNOWN_DATA: &[&str] = &["size_mib", "mount", "dirs", "description"];
pub(crate) const KNOWN_ROOT: &[&str] = &[
    "size_mib",
    "nix",
    "files",
    "text",
    "dirs",
    "share_images",
    "fix_pyc",
    "description",
];
/// The keys of `client:` (Milestone 409).
pub(crate) const KNOWN_CLIENT: &[&str] = &["partition", "files", "description"];
pub(crate) const KNOWN_GUEST: &[&str] = &[
    "ram_mib",
    "clock_start",
    "clock_after_cut",
    "outcomes_after_cut",
    "files_after_cut",
    "cpu",
    "cpu_cache",
    "kernel",
    "root",
    "reboot",
    "disks",
    "branch_tick",
    "clock_jitter",
    "work_clock",
    "cgroup2",
    "exact_tick",
    "path",
    "proc_io",
    "faults_file",
    "violation_logs",
    "resolv_conf",
    "ready_as_user",
    "hosts_own_name",
    "service_hostnames",
    "container_sysctls",
    "hostname_env",
    "description",
];
pub const KNOWN_KNOB: &[&str] = &[
    "token",
    "name",
    "default",
    "set",
    "values",
    "safe",
    "description",
];
pub const FAULT_KINDS: &[&str] = &[
    "kill",
    "pause",
    "network",
    "oneway",
    "cut",
    "clock",
    "disk",
    "freeze",
    "protocol",
    "corrupt",
    "powerloss",
    "term",
];
pub const NET_MODES: &[&str] = &["loopback", "bridge"];
pub const NET_BRIDGE: &str = "10.89.0.0/16";
pub const NET_GW: &str = "10.89.0.1";
pub const RAM_MIB_MIN: i128 = 256;
/// Guest RAM at most, in MiB (8 GiB on every engine since Milestone 179; before it 3072 on
/// x86_64 and 4096 on arm64).
pub const RAM_MIB_MAX: i128 = 8192;
pub const RAM_MIB_MAX_X86: i128 = RAM_MIB_MAX;
pub const RAM_MIB_MAX_ARM: i128 = RAM_MIB_MAX;
pub(crate) const KNOWN_ERRORS_TOP: &[&str] = &["level", "max", "services", "description"];
pub(crate) const KNOWN_ERRORS_SVC: &[&str] = &[
    "format",
    "level",
    "match",
    "ignore",
    "files",
    "normalize",
    "off",
    "description",
];
const ERR_FORMATS: &[&str] = &["auto", "redis", "none"];
pub(crate) const KNOWN_FAKE: &[&str] = &[
    "name",
    "port",
    "addr",
    "protocol",
    "idempotency",
    "ref",
    "routes",
    "tls",
    "description",
];
pub(crate) const KNOWN_PROXY: &[&str] = &[
    "name",
    "port",
    "addr",
    "protocol",
    "idempotency",
    "ref",
    "routes",
    "to",
    "service",
    "tls",
    "description",
];
pub(crate) const KNOWN_TLS: &[&str] = &["hosts", "port", "description"];
/// A host name a `tls:` endpoint answers for (lower case, as DNS names are compared).
const HOST_RE: &str = r"[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*";
pub(crate) const KNOWN_ROUTE: &[&str] = &[
    "name",
    "method",
    "path",
    "status",
    "code",
    "headers",
    "body",
    "message",
    "ref",
    "effect",
    "idempotent",
    "webhook",
    "save",
    "load",
    "errors",
    "if_header",
    "description",
];
pub(crate) const KNOWN_SAVE: &[&str] = &["key", "fields"];
pub(crate) const KNOWN_SIGN: &[&str] = &["header", "secret", "payload", "value", "encoding"];
pub(crate) const KNOWN_PROXY_ROUTE: &[&str] = &[
    "name",
    "method",
    "path",
    "ref",
    "effect",
    "idempotent",
    "errors",
    "if_header",
    "description",
];
pub(crate) const KNOWN_HOOK: &[&str] = &[
    "url",
    "method",
    "body",
    "headers",
    "delay_ms",
    "retries",
    "sign",
    "description",
];
// `query:` and `form:` names may carry brackets: the nested form encoding that Stripe, Rails and
// PHP use (`metadata[order_id]=o7`); hydo-world matches the decoded key as written.
const EXTRACT_RE: &str = r"(header:[A-Za-z0-9-]+|json:[A-Za-z0-9_.]+|query:[A-Za-z0-9_.\[\]-]+|form:[A-Za-z0-9_.\[\]-]+|path:[A-Za-z0-9_]+|pb:[1-9][0-9]*|body)";
const HOOK_VARS: &[&str] = &["seq", "ref", "idem", "fake", "route"];
pub(crate) const KNOWN_CHECK: &[&str] = &[
    "id",
    "type",
    "history",
    "model",
    "initial",
    "consistency",
    "msg",
    "final",
    "description",
];
const CHECK_TYPES: &[&str] = &["linearizable", "list-append"];
/// Milestone 571 (tentative number): the API consistency check (hydo-history's `api` module).
const API_CHECK: &str = "api-consistency";

/// The keys of a history check of any type: [`KNOWN_CHECK`] and a messages check's own.
pub(crate) fn known_check_all() -> Vec<&'static str> {
    let mut v = KNOWN_CHECK.to_vec();
    v.extend(messages::KEYS);
    v
}
const CHECK_LEVELS: &[&str] = &[
    "strict-serializable",
    "strong-session-serializable",
    "serializable",
    "strong-snapshot-isolation",
    "strong-session-snapshot-isolation",
    "snapshot-isolation",
];

/// Iterating a value as Python does: a list's items, a string's characters, a mapping's keys.
pub fn iter_of(v: &Value) -> R<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(crash(format!(
            "{} object is not iterable",
            repr_str(py::type_name(v))
        ))),
    }
}

/// `x or []` iterated.
pub fn or_iter(v: Option<&Value>) -> R<Vec<Value>> {
    match v {
        Some(x) if truthy(x) => iter_of(x),
        _ => Ok(Vec::new()),
    }
}

/// `x or {}`.
fn or_map(v: Option<&Value>) -> Value {
    match v {
        Some(x) if truthy(x) => x.clone(),
        _ => Value::Object(Map::new()),
    }
}

fn joined(xs: &[&str]) -> String {
    let mut v: Vec<&str> = xs.to_vec();
    v.sort();
    v.join(", ")
}

/// `_unknown(d, known, where)`.
pub fn unknown(dv: &Value, known: &[&str], wh: &str) -> R<()> {
    let keys = py::keys_of(dv)?;
    let bad: Vec<Value> = keys.into_iter().filter(|k| !in_strs(k, known)).collect();
    // a set: duplicates collapse
    let mut uniq: Vec<Value> = Vec::new();
    for b in bad {
        if !py::contains(&uniq, &b) {
            uniq.push(b);
        }
    }
    let bad = py::sorted_names(uniq)?;
    if !bad.is_empty() {
        return Err(err(format!(
            "{}: unknown field(s) {} (known: {})",
            wh,
            bad.iter().map(str_of).collect::<Vec<_>>().join(", "),
            joined(known)
        )));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Typ {
    Str,
    Int,
}

/// `_need(d, k, where, typ)`: the value (a str field's int/bool value comes back as its str()).
pub fn need(dv: &Value, k: &str, wh: &str, typ: Typ) -> R<Value> {
    let present = has(dv, k)?;
    let v = if present { Some(index(dv, k)?) } else { None };
    match v {
        None | Some(Value::Null) => return Err(err(format!("{wh}: missing required field '{k}'"))),
        Some(Value::String(s)) if s.is_empty() => {
            return Err(err(format!("{wh}: missing required field '{k}'")))
        }
        _ => {}
    }
    let v = v.cloned().unwrap_or(Value::Null);
    match typ {
        Typ::Str => {
            if is_int(&v) {
                return Ok(Value::String(str_of(&v)));
            }
            if !v.is_string() {
                return Err(err(format!("{wh}: field '{k}' must be a str")));
            }
            Ok(v)
        }
        Typ::Int => {
            if !is_int(&v) {
                return Err(err(format!("{wh}: field '{k}' must be a int")));
            }
            Ok(v)
        }
    }
}

fn need_str(dv: &Value, k: &str, wh: &str) -> R<String> {
    Ok(need(dv, k, wh, Typ::Str)?
        .as_str()
        .unwrap_or_default()
        .to_string())
}

fn obj_get<'a>(m: &'a Value, k: &str) -> Option<&'a Value> {
    m.as_object().and_then(|o| o.get(k))
}

fn has_netns(m: &Value) -> bool {
    obj_get(m, "network").is_some_and(|v| eq(v, &Value::String("bridge".into())))
}

fn bridge_addr_ok(a: &str) -> bool {
    match pyre::match_dollar(r"10\.89\.(\d{1,3})\.(\d{1,3})", a) {
        Some(g) => {
            g.iter().all(|x| {
                x.as_deref()
                    .and_then(|s| s.parse::<u32>().ok())
                    .is_some_and(|n| n <= 255)
            }) && !["10.89.0.0", NET_GW, "10.89.255.255"].contains(&a)
        }
        None => false,
    }
}

fn addrs_of(svcs: &[Value]) -> R<Vec<String>> {
    let mut out = Vec::new();
    for x in svcs {
        out.push(str_of(get(x, "addr")?.unwrap_or(&Value::Null)));
    }
    Ok(out)
}

/// Milestone 431: the refusal of a service name that is no shell identifier. A Compose name
/// such as `plane-db` gets the hydo name to write and the key that keeps its own name in
/// `/etc/hosts`.
fn name_refusal(wh: &str, n: &str) -> String {
    let mapped: String = n
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let base = format!(
        "{}: name {} must match [a-z][a-z0-9_]* (it becomes a shell identifier and the name of fault tokens such as K=<name>@3)",
        wh,
        repr_str(n)
    );
    if n.contains('-') && pyre::match_dollar(NAME_RE, &mapped).is_some() && host_name_ok(n) {
        format!(
            "{base}; write name: {mapped} and aliases: [{n}], so that {n} still resolves through /etc/hosts"
        )
    } else {
        base
    }
}

/// A host name of `/etc/hosts`: letters, digits, `-`, `_` and `.`, starting with a letter or a
/// digit, at most 63 bytes.
fn host_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 63
        && n.starts_with(|c: char| c.is_ascii_alphanumeric())
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Milestone 431: `aliases:`, more names of the service in the default `/etc/hosts` (a Compose
/// service's own name, such as `plane-db`, beside its hydo name `plane_db`).
fn validate_aliases(m: &Value, s: &Value, svcs: &[Value], wh: &str) -> R<()> {
    let Some(v) = obj_get(s, "aliases") else {
        return Ok(());
    };
    let Some(a) = v.as_array() else {
        return Err(err(format!(
            "{wh}: aliases: a list of host names (got {})",
            repr(v)
        )));
    };
    let own = str_of(obj_get(s, "name").unwrap_or(&Value::Null));
    for x in a {
        let n = x.as_str().unwrap_or_default();
        if !x.is_string() || !host_name_ok(n) {
            return Err(err(format!(
                "{wh}: aliases: {}: a host name (letters, digits, '-', '_' and '.', starting with a letter or a digit, at most 63 bytes)",
                repr(x)
            )));
        }
        let taken = svcs.iter().any(|o| {
            let on = str_of(obj_get(o, "name").unwrap_or(&Value::Null));
            on != own
                && (on == n
                    || obj_get(o, "aliases")
                        .and_then(Value::as_array)
                        .is_some_and(|l| l.iter().any(|y| y.as_str() == Some(n))))
        });
        if taken || n == own || n == "localhost" {
            return Err(err(format!(
                "{wh}: aliases: {} is already a name of this or another service",
                repr_str(n)
            )));
        }
    }
    let own_hosts = obj_get(m, "root")
        .and_then(|r| obj_get(r, "text"))
        .is_some_and(|t| obj_get(t, "/etc/hosts").is_some());
    if own_hosts && !a.is_empty() {
        return Err(err(format!(
            "{wh}: aliases: the manifest writes its own /etc/hosts (root.text), which hydo does not change; add the names there"
        )));
    }
    Ok(())
}

/// Milestone 488 (tentative number): `hostname:`, the service's own host name with
/// `guest.service_hostnames` (network: bridge), as Compose's `hostname:` gives a container one.
/// It may be the service's own name or one of its `aliases:`, never another service's name.
fn validate_hostname(s: &Value, svcs: &[Value], wh: &str, bridge: bool) -> R<()> {
    let Some(v) = obj_get(s, "hostname") else {
        return Ok(());
    };
    let h = v.as_str().unwrap_or_default();
    if !v.is_string() || !host_name_ok(h) || h == "localhost" {
        return Err(err(format!(
            "{wh}: hostname: {}: a host name (letters, digits, '-', '_' and '.', starting with a letter or a digit, at most 63 bytes)",
            repr(v)
        )));
    }
    if !bridge {
        return Err(err(format!(
            "{wh}: hostname: needs network: bridge (with network: loopback every service shares the guest's one host name)"
        )));
    }
    let own = str_of(obj_get(s, "name").unwrap_or(&Value::Null));
    let taken = svcs.iter().any(|o| {
        let on = str_of(obj_get(o, "name").unwrap_or(&Value::Null));
        on != own
            && (on == h
                || obj_get(o, "hostname").and_then(Value::as_str) == Some(h)
                || obj_get(o, "aliases")
                    .and_then(Value::as_array)
                    .is_some_and(|l| l.iter().any(|y| y.as_str() == Some(h))))
    });
    if taken {
        return Err(err(format!(
            "{wh}: hostname: {} is already a name of another service",
            repr_str(h)
        )));
    }
    Ok(())
}

fn validate_addr(s: &Value, svcs: &[Value], wh: &str, bridge: bool) -> R<()> {
    let Some(av) = obj_get(s, "addr") else {
        return Ok(());
    };
    let a = str_of(av);
    if bridge {
        if !bridge_addr_ok(&a) {
            return Err(err(format!(
                "{}: addr {}: with network: bridge, an address in {} other than {} (the bridge's own address) and the network/broadcast addresses",
                wh,
                repr_str(&a),
                NET_BRIDGE,
                NET_GW
            )));
        }
        if addrs_of(svcs)?.iter().filter(|x| **x == a).count() > 1 {
            return Err(err(format!("{wh}: addr {a} is used by two services")));
        }
        return Ok(());
    }
    let ok = match pyre::match_dollar(r"127\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})", &a) {
        Some(g) => g.iter().all(|x| {
            x.as_deref()
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|n| n <= 255)
        }),
        None => false,
    };
    if !ok || a == "127.0.0.1" {
        return Err(err(format!(
            "{}: addr {} must be a loopback address 127.x.y.z other than 127.0.0.1 (127.0.0.1 is the clients' and the init's own source address)",
            wh,
            repr_str(&a)
        )));
    }
    if addrs_of(svcs)?.iter().filter(|x| **x == a).count() > 1 {
        return Err(err(format!("{wh}: addr {a} is used by two services")));
    }
    Ok(())
}

/// `services[].version` and `services[].versions` (Milestone 238): the version names are
/// U='s, each once; a service of an image keeps its image (a version gives commands only).
fn validate_versions(s: &Value, wh: &str) -> R<()> {
    let vs = obj_get(s, "versions");
    let base = obj_get(s, "version");
    let ok_name = |v: &Value, at: &str| -> R<String> {
        let n = v.as_str().map(str::to_string).unwrap_or_default();
        // a {{param}} is replaced before the image is built: its value is checked there
        if n.contains("{{") || hydo_schedule::version_name_ok(&n) {
            return Ok(n);
        }
        Err(err(format!(
            "{wh}: {at} {} is not a version name (a letter or digit, then letters, digits, '.', \
             '_' and '-', at most {} bytes; U=<service>@<step>:<version> names it)",
            repr(v),
            hydo_schedule::VERSION_NAME_MAX
        )))
    };
    let Some(vs) = vs else {
        if base.is_some() {
            return Err(err(format!(
                "{wh}: version: names the version of cmd: among versions:; without versions: \
                 leave it out"
            )));
        }
        return Ok(());
    };
    let Value::Array(list) = vs else {
        return Err(err(format!(
            "{wh}: versions: a list of {{name:, cmd:, setup:, ready:}} entries"
        )));
    };
    let Some(base) = base else {
        return Err(err(format!(
            "{wh}: versions: needs version:, the name of the version cmd: runs (an upgrade's \
             rollback goes back to it)"
        )));
    };
    let mut names = vec![ok_name(base, "version:")?];
    // Milestone 392: each version of an image service runs an image of its own
    let image = obj_get(s, "image").is_some();
    if image && obj_get(s, "writable").is_some_and(|w| *w == Value::Bool(true) || w == "overlay") {
        return Err(err(format!(
            "{wh}: versions: of an image service with a writable root are not supported yet \
             (each version's root would need its own writable layer); mount the folders it \
             writes with mounts:"
        )));
    }
    if list.is_empty() {
        return Err(err(format!("{wh}: versions: at least one other version")));
    }
    for (j, v) in list.iter().enumerate() {
        let vw = format!("{wh}.versions[{j}]");
        if !v.is_object() {
            return Err(err(format!("{vw}: must be a mapping")));
        }
        if image {
            let known: Vec<&str> = KNOWN_VERSION
                .iter()
                .chain(KNOWN_VERSION_IMAGE)
                .copied()
                .collect();
            unknown(v, &known, &vw)?;
            if obj_get(v, "image").is_none() {
                return Err(err(format!(
                    "{vw}: a version of an image service needs image:, the image file it runs \
                     (MANIFEST.md \"Versions of a service and upgrades\")"
                )));
            }
            if let Some(e) = obj_get(v, "env") {
                if !(e.is_object() || e.is_null()) {
                    return Err(err(format!("{vw}: env: must be a mapping")));
                }
            }
        } else {
            let extra: Vec<&str> = KNOWN_VERSION_IMAGE
                .iter()
                .copied()
                .filter(|k| obj_get(v, k).is_some())
                .collect();
            if !extra.is_empty() {
                return Err(err(format!(
                    "{vw}: {} only for a service with image:",
                    extra.join(", ")
                )));
            }
            unknown(v, KNOWN_VERSION, &vw)?;
        }
        let n = need_str(v, "name", &vw)?;
        let n = ok_name(&Value::String(n), "name")?;
        if names.contains(&n) {
            return Err(err(format!(
                "{vw}: the version {} is named twice",
                repr_str(&n)
            )));
        }
        names.push(n);
        for k in ["cmd", "setup", "ready"] {
            if let Some(x) = obj_get(v, k) {
                if !x.is_string() {
                    return Err(err(format!("{vw}: {k}: a shell command (a string)")));
                }
            }
        }
    }
    Ok(())
}

fn int_in(v: &Value, lo: i128, hi: i128) -> bool {
    is_plain_int(v) && py::int_of(v).is_some_and(|i| lo <= i && i <= hi)
}

/// `validate(m)`: checks and normalises m in place (services/invariants default to lists,
/// `errors: true` becomes a mapping).
pub fn validate(m: &mut Value) -> R<()> {
    if !m.is_object() {
        return Err(err("the manifest must be a mapping"));
    }
    // emulators: become services and proxies (Milestone 242); what they became stays in
    // _emulators, which only the expansion writes
    let emu = m
        .as_object_mut()
        .and_then(|o| o.remove(crate::emulators::META));
    // browser: becomes a service, files, the workload and invariants (Milestone 253); what it
    // became stays in _browser
    let web = m
        .as_object_mut()
        .and_then(|o| o.remove(crate::browser::META));
    unknown(m, KNOWN_TOP, "top level")?;
    crate::emulators::expand(m)?;
    if let Some(e) = emu {
        m[crate::emulators::META] = e;
    }
    crate::browser::expand(m)?;
    if let Some(w) = web {
        m[crate::browser::META] = w;
    }
    if let Some(b) = obj_get(m, "buggify") {
        if !b.is_boolean() {
            return Err(err("buggify: must be true or false"));
        }
    }
    if obj_get(m, "buggify") == Some(&Value::Bool(true)) {
        for k in or_iter(obj_get(m, "knobs"))? {
            if k.is_object() && str_of(obj_get(&k, "token").unwrap_or(&Value::Null)) == "B" {
                return Err(err(
                    "buggify: true reserves the schedule token B (the BUGGIFY seed); rename the knob B",
                ));
            }
        }
    }
    if obj_get(m, "image").is_some() {
        return Err(err(
            "top level: 'image:' belongs to a service (services[].image: a Docker/OCI image file; MANIFEST.md)",
        ));
    }
    let name = need_str(m, "name", "top level")?;
    if !pyre::fullmatch(r"[a-z][a-z0-9-]*", &name) {
        return Err(err(format!(
            "name: use lowercase letters, digits and '-' (got {})",
            repr_str(&name)
        )));
    }
    let svcs_v = match obj_get(m, "services") {
        Some(x) if truthy(x) => x.clone(),
        _ => Value::Array(Vec::new()),
    };
    let Value::Array(svcs) = svcs_v.clone() else {
        return Err(err(
            "services: must be a list (it may be empty: a project that is only a workload)",
        ));
    };
    m["services"] = svcs_v;
    let net = obj_get(m, "network").cloned().unwrap_or(Value::Null);
    if !(net.is_null() || in_strs(&net, NET_MODES)) {
        return Err(err(format!(
            "network: loopback or bridge (got {})",
            repr(&net)
        )));
    }
    let bridge = has_netns(m);
    let mut seen: Vec<String> = Vec::new();
    for (i, s) in svcs.iter().enumerate() {
        let wh = format!("services[{i}]");
        if !s.is_object() {
            return Err(err(format!("{wh}: must be a mapping")));
        }
        unknown(s, KNOWN_SVC, &wh)?;
        let n = need_str(s, "name", &wh)?;
        if pyre::match_dollar(NAME_RE, &n).is_none() {
            return Err(err(name_refusal(&wh, &n)));
        }
        if seen.contains(&n) {
            return Err(err(format!(
                "{}: duplicate service name {}",
                wh,
                repr_str(&n)
            )));
        }
        seen.push(n);
        if obj_get(s, "image").is_none() {
            need(s, "cmd", &wh, Typ::Str)?;
        }
        need(s, "ready", &wh, Typ::Str)?;
        if let Some(Err(m)) = obj_get(s, "ready")
            .and_then(Value::as_str)
            .and_then(crate::tcp_ready)
        {
            return Err(err(format!("{wh}: {m}")));
        }
        if let Some(p) = obj_get(s, "port") {
            if !is_int(p) {
                return Err(err(format!("{wh}: port must be a number")));
            }
        }
        validate_addr(s, &svcs, &wh, bridge)?;
        validate_aliases(m, s, &svcs, &wh)?;
        validate_hostname(s, &svcs, &wh, bridge)?;
        if let Some(r) = obj_get(s, "restart") {
            crate::restart::Restart::parse(r).map_err(|m| err(format!("{wh}: restart: {m}")))?;
        }
        if let Some(b) = obj_get(s, "restart_may_fail") {
            if !b.is_boolean() {
                return Err(err(format!(
                    "{wh}: restart_may_fail: must be true or false"
                )));
            }
        }
        if let Some(b) = obj_get(s, "job") {
            if !b.is_boolean() {
                return Err(err(format!("{wh}: job: must be true or false")));
            }
        }
        if let Some(a) = obj_get(s, "start_after") {
            if !in_strs(a, &["ready", "started"]) {
                return Err(err(format!(
                    "{wh}: start_after: ready or started (got {})",
                    repr(a)
                )));
            }
        }
        if let Some(lg) = obj_get(s, "logs") {
            let Value::Array(a) = lg else {
                return Err(err(format!(
                    "{wh}: logs: a list of absolute paths of log files"
                )));
            };
            for x in a {
                if !x
                    .as_str()
                    .is_some_and(|p| p.starts_with('/') && !p.contains(['\n', '\'']))
                {
                    return Err(err(format!(
                        "{wh}: logs: {} is not an absolute path of a log file (for example /data/db/log/*.log)",
                        repr(x)
                    )));
                }
            }
        }
        if let Some(c) = obj_get(s, "compare") {
            if c.as_str().is_none_or(|x| x.trim().is_empty()) {
                return Err(err(format!(
                    "{wh}: compare: a command that prints the state the service stored, such as a SQL query or a scan of every key"
                )));
            }
        }
        // Milestone 372: the service's own wall clock
        if let Some(c) = obj_get(s, "clock") {
            if c.as_str() != Some("own") {
                return Err(err(format!(
                    "{wh}: clock: own is the only value (the service gets a wall clock of its own, which T=<svc>@<at>:<change> moves)"
                )));
            }
        }
        if let Some(b) = obj_get(s, "writable") {
            if !b.is_boolean() && b.as_str() != Some("overlay") {
                return Err(err(format!(
                    "{wh}: writable: must be true, false or overlay (a writable layer on the \
                     data disk that keeps only the changes)"
                )));
            }
        }
        // Milestone 434: paths of the image to leave out of the service's root
        if let Some(d) = obj_get(s, "drop") {
            let ok = d.as_array().is_some_and(|a| {
                a.iter().all(|x| {
                    x.as_str().is_some_and(|p| {
                        p.starts_with('/')
                            && !p.trim_matches('/').is_empty()
                            && !p.split('/').any(|c| c == ".." || c == ".")
                    })
                })
            });
            if !ok {
                return Err(err(format!(
                    "{wh}: drop: must be a list of absolute paths in the image (not / itself, \
                     without . or ..)"
                )));
            }
            if obj_get(s, "image").is_none() {
                return Err(err(format!(
                    "{wh}: drop: is for an image service (one with image:)"
                )));
            }
        }
        // Milestone 428: an image service's own parent process, and the limits of a process
        if let Some(b) = obj_get(s, "own_parent") {
            if !b.is_boolean() {
                return Err(err(format!("{wh}: own_parent: must be true or false")));
            }
            if obj_get(s, "image").is_none() {
                return Err(err(format!(
                    "{wh}: own_parent: is for an image service (image:); a service of the \
                     guest's root starts as its cmd: says, which can keep a shell as the \
                     program's parent"
                )));
            }
        }
        // Milestone 443 (tentative number): the program as process 1 of its own PID namespace
        if let Some(b) = obj_get(s, "pid_namespace") {
            if !b.is_boolean() {
                return Err(err(format!("{wh}: pid_namespace: must be true or false")));
            }
            if obj_get(s, "image").is_none() {
                return Err(err(format!(
                    "{wh}: pid_namespace: is for an image service (image:)"
                )));
            }
            if b.as_bool() == Some(true)
                && obj_get(s, "own_parent").and_then(Value::as_bool) == Some(false)
            {
                return Err(err(format!(
                    "{wh}: pid_namespace: true starts the program under a parent of its own in \
                     the guest's PID namespace, so own_parent: false cannot go with it"
                )));
            }
        }
        if let Some(u) = obj_get(s, "ulimits") {
            crate::ulimits::parse(u).map_err(|e| err(format!("{wh}: {e}")))?;
        }
        // Milestone 512 (tentative number): the service's kernel settings
        if let Some(u) = obj_get(s, "sysctls") {
            crate::sysctls::parse(u).map_err(|e| err(format!("{wh}: {e}")))?;
        }
        if let Some(f) = obj_get(s, "env_file") {
            if f.as_str().is_none_or(|p| p.trim().is_empty()) {
                return Err(err(format!(
                    "{wh}: env_file: a path of a file of KEY=VALUE lines, relative to hydo.yaml"
                )));
            }
        }
        if let Some(st) = obj_get(s, "storage") {
            crate::storage::Storage::of(st).map_err(|m| err(format!("{wh}: storage: {m}")))?;
        }
        validate_versions(s, &wh)?;
        for dep in or_iter(obj_get(s, "depends_on"))? {
            let mut names = Vec::new();
            for x in &svcs {
                names.push(get(x, "name")?.cloned().unwrap_or(Value::Null));
            }
            if !py::contains(&names, &dep) {
                return Err(err(format!(
                    "{}: depends_on names unknown service {}",
                    wh,
                    repr(&dep)
                )));
            }
        }
    }
    crate::storage::check_distinct(m).map_err(err)?;
    let wl = obj_get(m, "workload").cloned().unwrap_or(Value::Null);
    if !wl.is_object() {
        return Err(err("workload: required (steps + run)"));
    }
    unknown(&wl, KNOWN_WORKLOAD, "workload")?;
    let st = need(&wl, "steps", "workload", Typ::Int)?;
    let sti = py::int_of(&st).unwrap_or(0);
    if !(1..=1000).contains(&sti) {
        return Err(err("workload.steps: between 1 and 1000"));
    }
    need(&wl, "run", "workload", Typ::Str)?;
    let kind = obj_get(&wl, "kind").cloned().unwrap_or(Value::Null);
    if !(kind.is_null() || in_strs(&kind, WORKLOAD_KINDS)) {
        return Err(err(format!(
            "workload.kind: system or test (got {})",
            repr(&kind)
        )));
    }
    let invs = match obj_get(m, "invariants") {
        Some(x) if truthy(x) => x.clone(),
        _ => Value::Array(Vec::new()),
    };
    m["invariants"] = invs.clone();
    if !truthy(&invs) && !obj_get(m, "checks").is_some_and(truthy) {
        return Err(err(
            "invariants: at least one invariant (or one entry in checks:) is required (otherwise nothing is checked)",
        ));
    }
    let mut ids: Vec<String> = Vec::new();
    for (i, v) in iter_of(&invs)?.iter().enumerate() {
        let wh = format!("invariants[{i}]");
        unknown(v, KNOWN_INV, &wh)?;
        let vid = need_str(v, "id", &wh)?;
        if !pyre::fullmatch(r"[A-Za-z0-9_.\-]+", &vid) {
            return Err(err(format!(
                "{}: id {}: letters, digits, '.', '_' and '-' only",
                wh,
                repr_str(&vid)
            )));
        }
        if ids.contains(&vid) {
            return Err(err(format!("{}: duplicate id {}", wh, repr_str(&vid))));
        }
        ids.push(vid);
        need(v, "cmd", &wh, Typ::Str)?;
        let t = get(v, "type")?
            .cloned()
            .unwrap_or(Value::String("always".into()));
        if !in_strs(&t, &["always", "always_or_unreachable", "eventually"]) {
            return Err(err(format!(
                "{wh}: type must be always, always_or_unreachable or eventually"
            )));
        }
        if t == "eventually" {
            for k in ["every", "final"] {
                if has(v, k)? {
                    return Err(err(format!(
                        "{wh}: an eventually invariant has no {k}: (it is polled from its anchor until it holds or its deadline passes)"
                    )));
                }
            }
            let w = need(v, "within", &wh, Typ::Int)?;
            if w.is_boolean() || !int_in(&w, 1, 3600) {
                return Err(err(format!(
                    "{wh}: within is a whole number of seconds of guest time, 1..3600"
                )));
            }
            let after = get(v, "after")?
                .cloned()
                .unwrap_or(Value::String("heal".into()));
            if !in_strs(&after, LIVE_ANCHORS) {
                return Err(err(format!(
                    "{}: after must be one of {}",
                    wh,
                    LIVE_ANCHORS.join(", ")
                )));
            }
            if let Some(p) = obj_get(v, "poll") {
                if !is_plain_int(p) || py::int_of(p).unwrap_or(0) < 1 {
                    return Err(err(format!("{wh}: poll is a whole number of seconds >= 1")));
                }
            }
            continue;
        }
        for k in ["within", "after", "poll"] {
            if has(v, k)? {
                return Err(err(format!("{wh}: {k}: is only for type: eventually")));
            }
        }
        let has_every = has(v, "every")?;
        if has_every {
            let e = index(v, "every")?;
            if !is_int(e) || py::int_of(e).unwrap_or(0) < 1 {
                return Err(err(format!(
                    "{wh}: every is a whole number of seconds >= 1"
                )));
            }
        }
        let fin = match get(v, "final")? {
            Some(f) => truthy(f),
            None => !has_every,
        };
        if !fin && !has_every {
            return Err(err(format!(
                "{wh}: an invariant with final: false needs every:"
            )));
        }
    }
    let mut toks: Vec<String> = Vec::new();
    for (i, k) in or_iter(obj_get(m, "knobs"))?.iter().enumerate() {
        let wh = format!("knobs[{i}]");
        unknown(k, KNOWN_KNOB, &wh)?;
        let t = need_str(k, "token", &wh)?;
        if !pyre::fullmatch("[A-Z]", &t) || "KNCPTOFH".contains(t.as_str()) {
            return Err(err(format!(
                "{wh}: token must be one capital letter other than K N C P T O F H (fault tokens)"
            )));
        }
        if t == "A" {
            return Err(err(format!(
                "{wh}: token A is the schedule's reaction token (A=, M139); rename the knob"
            )));
        }
        if toks.contains(&t) {
            return Err(err(format!("{wh}: duplicate token {t}")));
        }
        toks.push(t);
        need(k, "default", &wh, Typ::Str)?;
        need(k, "set", &wh, Typ::Str)?;
    }
    // configs: the build parameters `hydo explore --configs` explores (Milestone 299)
    let svc_names: Vec<String> = or_iter(obj_get(m, "services"))?
        .iter()
        .filter_map(|s| obj_get(s, "name").map(str_of))
        .collect();
    crate::configs::validate(obj_get(m, "configs"), &svc_names)?;
    let faults = or_iter(obj_get(m, "faults"))?;
    for f in &faults {
        if matches!(f, Value::Array(_) | Value::Object(_)) {
            return Err(crash("unhashable type in faults:"));
        }
        if !in_strs(f, FAULT_KINDS) {
            return Err(err(format!(
                "faults: unknown kind {} (known: {})",
                repr(f),
                joined(FAULT_KINDS)
            )));
        }
    }
    if let Some(fm) = obj_get(m, "freeze_match") {
        if !fm.is_null() {
            let lists: Option<Vec<Value>> = match fm {
                Value::Array(_) => Some(vec![fm.clone()]),
                Value::Object(o) => Some(o.values().cloned().collect()),
                _ => None,
            };
            let extra_keys = matches!(fm, Value::Object(o) if o.keys().any(|k| k != "replies" && k != "requests"));
            let bad_list = lists.as_ref().is_some_and(|ls| {
                ls.iter().any(|l| match l {
                    Value::Array(xs) => xs.iter().any(|x| match x {
                        Value::String(s) => s.is_empty() || s.contains(':') || s.contains(' '),
                        _ => true,
                    }),
                    _ => true,
                })
            });
            if lists.is_none() || extra_keys || bad_list {
                return Err(err("freeze_match: a list of payload strings, or a mapping with lists replies: and requests:; each string non-empty, without spaces or colons (%xx escapes a byte)"));
            }
            let any_nonempty = lists.unwrap_or_default().iter().any(truthy);
            if any_nonempty && !py::contains(&faults, &Value::String("freeze".into())) {
                return Err(err("freeze_match: only with `freeze` in faults:"));
            }
        }
    }
    let data = or_map(obj_get(m, "data"));
    unknown(&data, KNOWN_DATA, "data")?;
    let root = or_map(obj_get(m, "root"));
    unknown(&root, KNOWN_ROOT, "root")?;
    if let Some(v) = obj_get(&root, "share_images") {
        if !v.is_boolean() {
            return Err(err("root.share_images: must be true or false"));
        }
    }
    if let Some(v) = obj_get(&root, "fix_pyc") {
        if !v.is_boolean() {
            return Err(err("root.fix_pyc: must be true or false"));
        }
    }
    client_section(m)?;
    let guest = or_map(obj_get(m, "guest"));
    unknown(&guest, KNOWN_GUEST, "guest")?;
    if has(&guest, "clock_after_cut")? {
        let c = index(&guest, "clock_after_cut")?;
        if !int_in(c, 1, 10 * 365 * 86400) {
            return Err(err(format!(
                "guest.clock_after_cut: whole seconds in [1, 315360000] (got {})",
                repr(c)
            )));
        }
    }
    // Milestone 431: the guest's resolv.conf and the readiness checks as the service's user
    for (k, what) in [
        (
            "resolv_conf",
            "a lookup of a name that /etc/hosts lacks fails at once",
        ),
        (
            "ready_as_user",
            "a readiness check runs hydo-oci of its own service as the service's user",
        ),
        // Milestone 482: the guest's own host name in hydo's /etc/hosts
        (
            "hosts_own_name",
            "hydo's /etc/hosts names the guest's own host name",
        ),
        // Milestone 488: each service's own host name (network: bridge)
        (
            "service_hostnames",
            "each service has its own host name, its hostname: or its name",
        ),
        // Milestone 512 (tentative number): Docker's sysctls and the variable HOSTNAME
        (
            "container_sysctls",
            "each service's network may use ports below 1024 as any user, as Docker sets it",
        ),
        (
            "hostname_env",
            "each image service gets the variable HOSTNAME, as Docker gives it",
        ),
    ] {
        if has(&guest, k)? {
            let c = index(&guest, k)?;
            if !c.is_boolean() {
                return Err(err(format!(
                    "guest.{k}: true ({what}) or false (got {})",
                    repr(c)
                )));
            }
        }
    }
    if obj_get(&guest, "service_hostnames") == Some(&Value::Bool(true)) && !has_netns(m) {
        return Err(err(
            "guest.service_hostnames: true needs network: bridge (with network: loopback every service shares the guest's network and its one host name)",
        ));
    }
    // Milestone 428: the ends of the services' logs after a failed verdict
    if has(&guest, "violation_logs")? {
        let c = index(&guest, "violation_logs")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.violation_logs: true (the end of each service's log is kept in the run's directory after a verdict that is not OK) or false (got {})",
                repr(c)
            )));
        }
    }
    if has(&guest, "outcomes_after_cut")? {
        let c = index(&guest, "outcomes_after_cut")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.outcomes_after_cut: true or false (got {})",
                repr(c)
            )));
        }
    }
    // Milestone 528 (tentative number): the run folder's files that the test names, across a cut
    if has(&guest, "files_after_cut")? {
        let c = index(&guest, "files_after_cut")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.files_after_cut: true or false (got {})",
                repr(c)
            )));
        }
    }
    // Milestone 415: the faults of the run in a file for its checks
    if has(&guest, "faults_file")? {
        let c = index(&guest, "faults_file")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.faults_file: true (every command gets $HYDO_FAULTS, the faults of the run so far) or false (got {})",
                repr(c)
            )));
        }
    }
    // Milestone 263 (docs/design/devices.md): a reboot the guest asks for, and added disks
    if has(&guest, "reboot")? {
        let c = index(&guest, "reboot")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.reboot: true (a guest program may ask for a reboot with the console line HYDO-REBOOT) or false (got {})",
                repr(c)
            )));
        }
    }
    if has(&guest, "disks")? {
        guest_disks(index(&guest, "disks")?)?;
    }
    // Milestone 274 (docs/design/exit-free-loops.md): the KVM engine's branch tick
    if has(&guest, "branch_tick")? {
        let c = index(&guest, "branch_tick")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.branch_tick: true (the KVM engine interrupts code without VM exits after a count of its branches) or false (got {})",
                repr(c)
            )));
        }
    }
    // Milestone 454: seeded clock reads (hvx and KVM; the Mac engine since Milestone 481) and the
    // KVM engine's clock of the guest's work
    for (k, what) in [
        (
            "clock_jitter",
            "each read of the guest's clock moves it by a seeded amount, so entropy sources that time short work start",
        ),
        (
            "work_clock",
            "the KVM engine's clock also counts the guest's branches between exits",
        ),
    ] {
        if has(&guest, k)? {
            let c = index(&guest, k)?;
            if !c.is_boolean() {
                return Err(err(format!(
                    "guest.{k}: true ({what}) or false (got {})",
                    repr(c)
                )));
            }
        }
    }
    // Milestone 283: the cgroup2 mount at every boot (on from the fingerprint epoch 4)
    if has(&guest, "cgroup2")? {
        let c = index(&guest, "cgroup2")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.cgroup2: true (hydo mounts cgroup2 on /sys/fs/cgroup at every boot; the default) or false (got {})",
                repr(c)
            )));
        }
    }
    // Milestone 348: the project's commands get a PATH (on from the fingerprint epoch 6)
    if has(&guest, "path")? {
        let c = index(&guest, "path")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.path: true (every command hydo starts gets PATH, so its programs find hydo-oci and the guest's programs by name) or false (the default; got {})",
                repr(c)
            )));
        }
    }
    // Milestone 376: the Mac and KVM guest kernels with /proc/<pid>/io (from the fingerprint
    // epoch 7)
    if has(&guest, "proc_io")? {
        let c = index(&guest, "proc_io")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.proc_io: true (the Mac and KVM engines boot a guest kernel with /proc/<pid>/io; the default) or false (the guest kernels of the fingerprint epoch 6, without the file) (got {})",
                repr(c)
            )));
        }
    }
    // Milestones 319 and 323: hvx's guest kernel keeps time with its TSC
    if has(&guest, "exact_tick")? {
        let c = index(&guest, "exact_tick")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.exact_tick: true (the hvx engine's guest keeps time with its TSC; the default) or false (got {})",
                repr(c)
            )));
        }
    }
    if has(&guest, "cpu_cache")? {
        let c = index(&guest, "cpu_cache")?;
        if !c.is_boolean() {
            return Err(err(format!(
                "guest.cpu_cache: true (the guest's CPUID describes its caches; x86_64 only; the default) or false (got {})",
                repr(c)
            )));
        }
    }
    if has(&guest, "kernel")? {
        let k = index(&guest, "kernel")?;
        if !in_strs(k, KERNEL_VARIANTS) {
            return Err(err(format!(
                "guest.kernel: containers (a guest kernel with what containers and Kubernetes need, on the Mac and KVM engines) (got {})",
                repr(k)
            )));
        }
    }
    if has(&guest, "root")? {
        let r = index(&guest, "root")?;
        if !in_strs(r, ROOT_PLACES) {
            return Err(err(format!(
                "guest.root: memory (the Mac engine's root is the initramfs, in guest RAM) or disk (a read-only ext4 root on the image's disk; the default with browser:) (got {})",
                repr(r)
            )));
        }
    }
    if has(&guest, "cpu")? {
        let c = index(&guest, "cpu")?;
        if !in_strs(c, &["v2", "v3"]) {
            return Err(err(format!(
                "guest.cpu: v2 (the default: x86-64-v2, no AVX) or v3 (adds AVX/AVX2, FMA, BMI1/2, F16C, LZCNT, MOVBE, XSAVE; x86_64 only) (got {})",
                repr(c)
            )));
        }
    }
    if has(&guest, "ram_mib")? {
        let r = index(&guest, "ram_mib")?;
        if !int_in(r, RAM_MIB_MIN, RAM_MIB_MAX) {
            return Err(err(format!(
                "guest.ram_mib: a whole number of MiB in [{}, {}] (got {})",
                RAM_MIB_MIN,
                RAM_MIB_MAX,
                repr(r)
            )));
        }
    }
    validate_network(m)?;
    validate_groups(m)?;
    validate_steer(m)?;
    validate_perf(m)?;
    validate_contracts(m)?;
    validate_clock_points(m)?;
    validate_checks(m, &ids)?;
    validate_world(m)?;
    validate_errors(m)?;
    Ok(())
}

fn validate_network(m: &Value) -> R<()> {
    let Some(n) = obj_get(m, "network") else {
        return Ok(());
    };
    if !in_strs(n, NET_MODES) {
        return Err(err(format!(
            "network: loopback or bridge (got {})",
            repr(n)
        )));
    }
    if has_netns(m) {
        for (i, s) in iter_of(&m["services"])?.iter().enumerate() {
            if !has(s, "addr")? {
                return Err(err(format!(
                    "services[{i}]: network: bridge gives every service its own network namespace and address: addr: required (an address in {NET_BRIDGE} other than {NET_GW})"
                )));
            }
        }
    }
    Ok(())
}

/// `clock_points:` (Milestone 225): the times a clock fault may step the clock to, each a
/// clock point of the schedule language (`T=<at>:@<point>`).
fn validate_clock_points(m: &Value) -> R<()> {
    let Some(vs) = obj_get(m, "clock_points") else {
        return Ok(());
    };
    let Value::Array(vs) = vs else {
        return Err(err(
            "clock_points: a list of clock points such as \"@:10\" or \"@month+10m\"",
        ));
    };
    for (i, v) in vs.iter().enumerate() {
        let Value::String(t) = v else {
            return Err(err(format!(
                "clock_points[{i}]: a clock point in quotes, such as \"@month+10m\""
            )));
        };
        hydo_schedule::ClockPoint::parse(t, &format!("clock_points[{i}]"))
            .map_err(|e| err(e.message))?;
    }
    Ok(())
}

/// The keys of `perf:` (Milestone 237).
pub const KNOWN_PERF: &[&str] = &["steps", "threshold", "description"];

/// `perf:` (Milestone 237): measure the workload's work, per step and as a whole, for `hydo
/// perf compare`.
fn validate_perf(m: &Value) -> R<()> {
    let Some(p) = obj_get(m, "perf") else {
        return Ok(());
    };
    if !p.is_object() {
        return Err(err(
            "perf: a mapping, such as {steps: true, threshold: 0.5} ({} for the defaults)",
        ));
    }
    unknown(p, KNOWN_PERF, "perf")?;
    if let Some(s) = obj_get(p, "steps") {
        if !s.is_boolean() {
            return Err(err(format!("perf.steps: true or false (got {})", repr(s))));
        }
    }
    if let Some(t) = obj_get(p, "threshold") {
        let ok = perf_threshold(t).is_some_and(|x| (0.0..=100.0).contains(&x));
        if !ok {
            return Err(err(format!(
                "perf.threshold: a percentage from 0 to 100, such as 0.5 (got {})",
                repr(t)
            )));
        }
    }
    Ok(())
}

/// The keys of a `contracts:` entry (Milestone 241).
pub const KNOWN_CONTRACTS: &[&str] = &[
    "program",
    "sources",
    "error_paths",
    "all_functions",
    "description",
];

/// `contracts:` (Milestone 241): programs of `root.files` with `// hydo:` comments in their
/// sources.
fn validate_contracts(m: &Value) -> R<()> {
    let Some(vs) = obj_get(m, "contracts") else {
        return Ok(());
    };
    let Value::Array(vs) = vs else {
        return Err(err(
            "contracts: a list of {program: <path in the guest>, sources: [<folder>, ...]} entries",
        ));
    };
    let mut seen: Vec<String> = Vec::new();
    for (i, v) in vs.iter().enumerate() {
        let wh = format!("contracts[{i}]");
        if !v.is_object() {
            return Err(err(format!("{wh}: must be a mapping")));
        }
        unknown(v, KNOWN_CONTRACTS, &wh)?;
        let program = need_str(v, "program", &wh)?;
        if !program.starts_with('/') {
            return Err(err(format!(
                "{wh}: program: the program's absolute path in the guest (got {})",
                repr_str(&program)
            )));
        }
        if seen.contains(&program) {
            return Err(err(format!("{wh}: program {program} is listed twice")));
        }
        seen.push(program.clone());
        match obj_get(v, "sources") {
            Some(Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_string) => {}
            _ => {
                return Err(err(format!(
                    "{wh} ({program}): sources: a list of folders (or files) of the program's \
                     sources, relative to the manifest"
                )))
            }
        }
        // Milestone 306: the program's error paths; Milestone 394: every function
        for key in ["error_paths", "all_functions"] {
            if let Some(b) = obj_get(v, key) {
                if !b.is_boolean() {
                    return Err(err(format!(
                        "{wh} ({program}): {key}: must be true or false"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// `perf.threshold` as a number: a number, or its text (hydo's YAML reads 0.5 as "0.5").
pub fn perf_threshold(t: &Value) -> Option<f64> {
    match t {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

/// The keys of a `steer:` entry (Milestone 209).
pub const KNOWN_STEER: &[&str] = &["id", "match", "goal", "description"];

/// `steer:` (Milestone 209): numbers in the console lines that say how close a run came to
/// failing, for `hydo explore --steer <id>`.
fn validate_steer(m: &Value) -> R<()> {
    let Some(vs) = obj_get(m, "steer") else {
        return Ok(());
    };
    let Value::Array(vs) = vs else {
        return Err(err(
            "steer: a list of {id:, match: <regular expression>, goal: min|max} entries",
        ));
    };
    let mut ids: Vec<String> = Vec::new();
    for (i, v) in vs.iter().enumerate() {
        let wh = format!("steer[{i}]");
        if !v.is_object() {
            return Err(err(format!("{wh}: must be a mapping")));
        }
        unknown(v, KNOWN_STEER, &wh)?;
        let id = need_str(v, "id", &wh)?;
        if pyre::match_dollar(r"[a-z][a-z0-9_.\-]*", &id).is_none() {
            return Err(err(format!(
                "{wh}: id: lowercase letters, digits, '_', '.' and '-', starting with a letter (got {})",
                repr_str(&id)
            )));
        }
        if ids.contains(&id) {
            return Err(err(format!(
                "{wh}: the id {} is declared twice",
                repr_str(&id)
            )));
        }
        ids.push(id.clone());
        let re = need_str(v, "match", &wh)?;
        if let Err(e) = regex::Regex::new(&re) {
            return Err(err(format!(
                "{wh} ({id}): match: not a regular expression: {}",
                e.to_string().lines().last().unwrap_or("")
            )));
        }
        if let Some(g) = obj_get(v, "goal") {
            if !matches!(g.as_str(), Some("min" | "max")) {
                return Err(err(format!(
                    "{wh} ({id}): goal: min or max (got {})",
                    repr(g)
                )));
            }
        }
    }
    Ok(())
}

/// `groups:` (Milestone 195): named sets of services that fault tokens select from.
fn validate_groups(m: &Value) -> R<()> {
    let Some(gs) = obj_get(m, "groups") else {
        return Ok(());
    };
    let Value::Array(gs) = gs else {
        return Err(err(
            "groups: a list of {name:, services: [...], primary:} entries",
        ));
    };
    let svcs: Vec<String> = iter_of(&m["services"])?
        .iter()
        .map(|s| str_of(obj_get(s, "name").unwrap_or(&Value::Null)))
        .collect();
    let mut names: Vec<String> = Vec::new();
    for (i, g) in gs.iter().enumerate() {
        let wh = format!("groups[{i}]");
        if !g.is_object() {
            return Err(err(format!("{wh}: must be a mapping")));
        }
        unknown(g, KNOWN_GROUP, &wh)?;
        let n = need_str(g, "name", &wh)?;
        if pyre::match_dollar(NAME_RE, &n).is_none() {
            return Err(err(format!(
                "{wh}: name: lowercase letters, digits and '_', starting with a letter (got {})",
                repr_str(&n)
            )));
        }
        if names.contains(&n) {
            return Err(err(format!(
                "{wh}: the group {} is declared twice",
                repr_str(&n)
            )));
        }
        names.push(n.clone());
        let Some(Value::Array(members)) = obj_get(g, "services") else {
            return Err(err(format!(
                "{wh} ({n}): services: a list of the group's services"
            )));
        };
        if members.is_empty() {
            return Err(err(format!("{wh} ({n}): services: at least one service")));
        }
        let mut seen: Vec<String> = Vec::new();
        for s in members {
            let s = str_of(s);
            if !svcs.contains(&s) {
                return Err(err(format!(
                    "{wh} ({n}): services: {} is not a service of this manifest",
                    repr_str(&s)
                )));
            }
            if seen.contains(&s) {
                return Err(err(format!(
                    "{wh} ({n}): services: {} is listed twice",
                    repr_str(&s)
                )));
            }
            seen.push(s);
        }
        if let Some(p) = obj_get(g, "primary") {
            if !p.is_string() || str_of(p).trim().is_empty() {
                return Err(err(format!(
                    "{wh} ({n}): primary: a shell command that prints the current primary's \
                     service name"
                )));
            }
        }
        if let Some(r) = obj_get(g, "restart") {
            if !matches!(r.as_str(), Some("one-by-one" | "together")) {
                return Err(err(format!(
                    "{wh} ({n}): restart: one-by-one (each member after the one before is \
                     ready, the default) or together (every killed member started, then each \
                     one's readiness checked)"
                )));
            }
        }
        if let Some(r) = obj_get(g, "links") {
            if !matches!(r.as_str(), Some("depends_on" | "all")) {
                return Err(err(format!(
                    "{wh} ({n}): links: depends_on (the explorer cuts the links between members \
                     that name each other in depends_on, the default) or all (every two members)"
                )));
            }
        }
        // Milestone 401: the system's own commands that change the cluster's members
        for k in ["remove", "add"] {
            if let Some(c) = obj_get(g, k) {
                if !c.is_string() || str_of(c).trim().is_empty() {
                    return Err(err(format!(
                        "{wh} ({n}): {k}: a shell command that {} one member (named by \
                         $HYDO_MEMBER) {} the cluster",
                        if k == "remove" { "removes" } else { "adds" },
                        if k == "remove" { "from" } else { "to" }
                    )));
                }
            }
        }
        if obj_get(g, "add").is_some() && obj_get(g, "remove").is_none() {
            return Err(err(format!(
                "{wh} ({n}): add: needs remove: (J= removes a member first and adds it again \
                 later)"
            )));
        }
    }
    Ok(())
}

fn validate_checks(m: &Value, inv_ids: &[String]) -> R<()> {
    let Some(cs) = obj_get(m, "checks") else {
        return Ok(());
    };
    if cs.is_null() {
        return Ok(());
    }
    let Value::Array(list) = cs else {
        return Err(err(
            "checks: a non-empty list of history checks (hydo/HISTORIES.md)",
        ));
    };
    if list.is_empty() {
        return Err(err(
            "checks: a non-empty list of history checks (hydo/HISTORIES.md)",
        ));
    }
    let mut ids: Vec<String> = inv_ids.to_vec();
    for (i, c) in list.iter().enumerate() {
        let wh = format!("checks[{i}]");
        if !c.is_object() {
            return Err(err(format!("{wh}: must be a mapping")));
        }
        // a messages check has its own keys (docs/design/messaging.md); the others keep theirs
        let is_messages = obj_get(c, "type").and_then(Value::as_str) == Some(messages::TYPE);
        if is_messages {
            unknown(c, &known_check_all(), &wh)?;
        } else {
            unknown(c, KNOWN_CHECK, &wh)?;
        }
        let cid = need_str(c, "id", &wh)?;
        if !pyre::fullmatch(r"[A-Za-z0-9_.\-]+", &cid) {
            return Err(err(format!(
                "{}: id {}: letters, digits, '.', '_' and '-' only",
                wh,
                repr_str(&cid)
            )));
        }
        if ids.contains(&cid) {
            return Err(err(format!(
                "{}: id {} is already used by an invariant or another check",
                wh,
                repr_str(&cid)
            )));
        }
        ids.push(cid);
        let t = need_str(c, "type", &wh)?;
        // (the message keeps its recorded words: a messages check is told apart above)
        if !CHECK_TYPES.contains(&t.as_str()) && t != messages::TYPE && t != API_CHECK {
            return Err(err(format!(
                "{}: type must be one of {}",
                wh,
                CHECK_TYPES.join(", ")
            )));
        }
        let h = need_str(c, "history", &wh)?;
        if !pyre::fullmatch(r"[A-Za-z0-9_.\-]+", &h) {
            return Err(err(format!(
                "{}: history {}: letters, digits, '.', '_' and '-' only",
                wh,
                repr_str(&h)
            )));
        }
        if t == messages::TYPE {
            // Milestone 374: another messages check's final: may be this check's drain
            let shared_drain = list.iter().enumerate().any(|(j, o)| {
                j != i
                    && obj_get(o, "type").and_then(Value::as_str) == Some(messages::TYPE)
                    && obj_get(o, "final").is_some_and(truthy)
            });
            messages::validate(c, &wh, shared_drain)?;
        } else if t == API_CHECK {
            // Milestone 571 (tentative number): its records and its properties are fixed
            for k in ["model", "initial", "consistency"] {
                if obj_get(c, k).is_some() {
                    return Err(err(format!(
                        "{wh}: {k}: is not a key of type: {API_CHECK} (hydo guide api-consistency)"
                    )));
                }
            }
        } else if t == "linearizable" {
            let model = obj_get(c, "model")
                .cloned()
                .unwrap_or(Value::String("register".into()));
            if !in_strs(&model, &["register", "cas"]) {
                return Err(err(format!("{wh}: model must be register or cas")));
            }
            let init = obj_get(c, "initial")
                .cloned()
                .unwrap_or(Value::String("nil".into()));
            if !in_strs(&init, &["nil", "any"]) {
                return Err(err(format!(
                    "{wh}: initial must be nil (keys start absent) or any (unknown)"
                )));
            }
            if obj_get(c, "consistency").is_some() {
                return Err(err(format!("{wh}: consistency: is for type: list-append")));
            }
        } else {
            let lv = obj_get(c, "consistency")
                .cloned()
                .unwrap_or(Value::String("strict-serializable".into()));
            if !in_strs(&lv, CHECK_LEVELS) {
                return Err(err(format!(
                    "{}: consistency must be one of {}",
                    wh,
                    CHECK_LEVELS.join(", ")
                )));
            }
            for k in ["model", "initial"] {
                if obj_get(c, k).is_some() {
                    return Err(err(format!("{wh}: {k}: is for type: linearizable")));
                }
            }
        }
        if let Some(f) = obj_get(c, "final") {
            if !f.is_string() {
                return Err(err(format!("{wh}: final: is a shell command")));
            }
        }
    }
    Ok(())
}

fn world_addr(x: &Value, wh: &str, bridge: bool) -> R<String> {
    if bridge {
        let a = str_of(obj_get(x, "addr").unwrap_or(&Value::String(NET_GW.into())));
        if a != NET_GW && !bridge_addr_ok(&a) {
            return Err(err(format!(
                "{}: addr {}: with network: bridge, an address in {} (default {}, the bridge's own address)",
                wh,
                repr_str(&a),
                NET_BRIDGE,
                NET_GW
            )));
        }
        return Ok(a);
    }
    let a = str_of(obj_get(x, "addr").unwrap_or(&Value::String("127.0.0.1".into())));
    let ok = match pyre::match_dollar(r"127\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})", &a) {
        Some(g) => g.iter().all(|x| {
            x.as_deref()
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|n| n <= 255)
        }),
        None => false,
    };
    if !ok {
        return Err(err(format!(
            "{}: addr {} must be a loopback address 127.x.y.z",
            wh,
            repr_str(&a)
        )));
    }
    Ok(a)
}

fn validate_world(m: &Value) -> R<()> {
    let fakes = match obj_get(m, "fakes") {
        Some(x) if truthy(x) => x.clone(),
        _ => Value::Array(Vec::new()),
    };
    let proxies = match obj_get(m, "proxies") {
        Some(x) if truthy(x) => x.clone(),
        _ => Value::Array(Vec::new()),
    };
    let (Value::Array(fakes), Value::Array(proxies)) = (fakes, proxies) else {
        return Err(err("fakes: and proxies: are lists"));
    };
    let services = iter_of(&m["services"])?;
    let mut svcs: Map<String, Value> = Map::new();
    for s in &services {
        svcs.insert(str_of(index(s, "name")?), s.clone());
    }
    let bridge = has_netns(m);
    let host_re = if bridge {
        r"10\.89\.\d+\.\d+"
    } else {
        r"127\.\d+\.\d+\.\d+"
    };
    let where_kind = if bridge {
        "bridge address 10.89.x.y"
    } else {
        "loopback address"
    };
    let mut used: Vec<((String, i128), String)> = Vec::new();
    for s in &services {
        if obj_get(s, "port").is_some_and(truthy) {
            let key = (
                str_of(obj_get(s, "addr").unwrap_or(&Value::String("127.0.0.1".into()))),
                py::int_of(&s["port"]).unwrap_or(0),
            );
            let who = format!("service {}", str_of(&s["name"]));
            match used.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1 = who,
                None => used.push((key, who)),
            }
        }
    }
    let svc_addrs: Vec<String> = services
        .iter()
        .map(|s| str_of(obj_get(s, "addr").unwrap_or(&Value::Null)))
        .collect();
    let mut names: Vec<String> = Vec::new();
    // `tls:` listeners: endpoints may share one (address, port), told apart by host name
    let mut tls_lis: Vec<((String, i128), String)> = Vec::new();
    let mut tls_hosts: Vec<String> = Vec::new();
    for (kind, lst, known) in [
        ("fakes", &fakes, KNOWN_FAKE),
        ("proxies", &proxies, KNOWN_PROXY),
    ] {
        let singular = if kind == "fakes" { "fake" } else { "proxy" };
        for (i, e) in lst.iter().enumerate() {
            let wh = format!("{kind}[{i}]");
            if !e.is_object() {
                return Err(err(format!("{wh}: must be a mapping")));
            }
            unknown(e, known, &wh)?;
            let n = need_str(e, "name", &wh)?;
            if pyre::match_dollar(NAME_RE, &n).is_none() {
                return Err(err(format!(
                    "{}: name {} must match [a-z][a-z0-9_]* (fault tokens name it: H={}@...)",
                    wh,
                    repr_str(&n),
                    n
                )));
            }
            if names.contains(&n) || svcs.contains_key(&n) || n == "workload" {
                return Err(err(format!(
                    "{}: name {} is already a service, fake or proxy",
                    wh,
                    repr_str(&n)
                )));
            }
            names.push(n.clone());
            let port = obj_get(e, "port").cloned().unwrap_or(Value::Null);
            if !int_in(&port, 1, 65535) {
                return Err(err(format!("{wh}: port: required, a TCP port number")));
            }
            let pnum = py::int_of(&port).unwrap_or(0);
            let ap = (world_addr(e, &wh, bridge)?, pnum);
            if bridge && svc_addrs.contains(&ap.0) {
                return Err(err(format!(
                    "{}: addr {} is a service's address (that service has its own network namespace); give the {} its own address on the bridge",
                    wh, ap.0, singular
                )));
            }
            if let Some((_, who)) = used.iter().chain(tls_lis.iter()).find(|(k, _)| *k == ap) {
                return Err(err(format!(
                    "{}: {}:{} is already used by {}",
                    wh, ap.0, pnum, who
                )));
            }
            used.push((ap.clone(), format!("{singular} {n}")));
            if let Some(t) = obj_get(e, "tls") {
                let tw = format!("{wh}.tls");
                if !t.is_object() {
                    return Err(err(format!(
                        "{tw}: a mapping {{hosts: [<host name>, ...], port: <default 443>}}"
                    )));
                }
                unknown(t, KNOWN_TLS, &tw)?;
                let hosts = match obj_get(t, "hosts") {
                    Some(Value::Array(a)) if !a.is_empty() => a.clone(),
                    _ => {
                        return Err(err(format!(
                            "{tw}: hosts: a list of the host names the system calls (e.g. [api.stripe.com])"
                        )))
                    }
                };
                for h in &hosts {
                    let hs = match h {
                        Value::String(s) => s.clone(),
                        _ => String::new(),
                    };
                    if hs.len() > 253 || !pyre::fullmatch(HOST_RE, &hs) {
                        return Err(err(format!(
                            "{}: hosts: {} is not a host name (lower-case letters, digits, '-' and '.'; no wildcard)",
                            tw,
                            repr(h)
                        )));
                    }
                    if tls_hosts.contains(&hs) || svcs.contains_key(&hs) || names.contains(&hs) {
                        return Err(err(format!(
                            "{}: hosts: {} is already the name of a service or of another tls: endpoint",
                            tw,
                            repr_str(&hs)
                        )));
                    }
                    tls_hosts.push(hs);
                }
                let tp = obj_get(t, "port").cloned().unwrap_or(Value::from(443));
                if !int_in(&tp, 1, 65535) {
                    return Err(err(format!("{tw}: port: a TCP port number (default 443)")));
                }
                let tap = (ap.0.clone(), py::int_of(&tp).unwrap_or(443));
                if let Some((_, who)) = used.iter().find(|(k, _)| *k == tap) {
                    return Err(err(format!(
                        "{}: {}:{} is already used by {}",
                        tw, tap.0, tap.1, who
                    )));
                }
                tls_lis.push((tap, format!("the tls: listener of {singular} {n}")));
            }
            let proto = obj_get(e, "protocol")
                .cloned()
                .unwrap_or(Value::String("http".into()));
            let protos: &[&str] = if kind == "fakes" {
                &["http", "grpc"]
            } else {
                &["http", "grpc", "tcp"]
            };
            if !in_strs(&proto, protos) {
                return Err(err(format!(
                    "{}: protocol must be {}",
                    wh,
                    if kind == "fakes" {
                        "http or grpc"
                    } else {
                        "http, grpc or tcp"
                    }
                )));
            }
            for k in ["idempotency", "ref"] {
                if let Some(x) = obj_get(e, k) {
                    if pyre::match_dollar(EXTRACT_RE, &str_of(x)).is_none() {
                        return Err(err(format!(
                            "{}: {} {}: one of header:<Name>, json:<field>, query:<name>, form:<name>, path:<name|n>, pb:<field number>, body",
                            wh,
                            k,
                            repr(x)
                        )));
                    }
                }
            }
            if kind == "proxies" {
                let has_to = obj_get(e, "to").is_some();
                let has_svc = obj_get(e, "service").is_some();
                if has_to == has_svc {
                    return Err(err(format!(
                        "{wh}: give exactly one of to: <host:port> or service: <name>"
                    )));
                }
                if has_svc {
                    let sv = &e["service"];
                    if matches!(sv, Value::Array(_) | Value::Object(_)) {
                        return Err(crash("unhashable type as a service name"));
                    }
                    let t = match sv {
                        Value::String(s) => svcs.get(s),
                        _ => None,
                    };
                    if !t.is_some_and(|t| truthy(t) && obj_get(t, "port").is_some_and(truthy)) {
                        return Err(err(format!(
                            "{}: service {} is not a service with a port:",
                            wh,
                            repr(sv)
                        )));
                    }
                } else if !pyre::fullmatch(&format!(r"{host_re}:\d+"), &str_of(&e["to"])) {
                    return Err(err(format!(
                        "{}: to {} must be <{}>:<port>",
                        wh,
                        repr(&e["to"]),
                        where_kind
                    )));
                }
                if proto == "tcp" && obj_get(e, "routes").is_some_and(truthy) {
                    return Err(err(format!(
                        "{wh}: a tcp proxy has no routes (one connection = one request, route conn)"
                    )));
                }
            }
            let routes = or_iter(obj_get(e, "routes"))?;
            if kind == "fakes" && routes.is_empty() {
                return Err(err(format!("{wh}: routes: at least one")));
            }
            let mut rn: Vec<String> = Vec::new();
            for (j, r) in routes.iter().enumerate() {
                let rw = format!("{wh}.routes[{j}]");
                if !r.is_object() {
                    return Err(err(format!("{rw}: must be a mapping")));
                }
                unknown(
                    r,
                    if kind == "fakes" {
                        KNOWN_ROUTE
                    } else {
                        KNOWN_PROXY_ROUTE
                    },
                    &rw,
                )?;
                let x = need_str(r, "name", &rw)?;
                if pyre::match_dollar(NAME_RE, &x).is_none()
                    || rn.contains(&x)
                    || x == "any"
                    || x == "conn"
                {
                    return Err(err(format!(
                        "{}: name {}: [a-z][a-z0-9_]*, unique, not 'any' or 'conn'",
                        rw,
                        repr_str(&x)
                    )));
                }
                rn.push(x);
                if let Some(rf) = obj_get(r, "ref") {
                    if pyre::match_dollar(EXTRACT_RE, &str_of(rf)).is_none() {
                        return Err(err(format!(
                            "{}: ref {} is not an extractor (see MANIFEST.md)",
                            rw,
                            repr(rf)
                        )));
                    }
                }
                for k in ["status", "code"] {
                    if let Some(v) = obj_get(r, k) {
                        if !is_plain_int(v) {
                            return Err(err(format!("{rw}: {k} must be a number")));
                        }
                    }
                }
                if let Some(msg) = obj_get(r, "message") {
                    if !pyre::fullmatch("(?:[0-9a-fA-F]{2})*", &str_of(msg)) {
                        return Err(err(format!("{rw}: message is the protobuf bytes in hex")));
                    }
                }
                for k in ["effect", "idempotent"] {
                    if let Some(v) = obj_get(r, k) {
                        if !v.is_boolean() {
                            return Err(err(format!("{rw}: {k} is true or false")));
                        }
                    }
                }
                if kind == "proxies"
                    && obj_get(r, "idempotent").is_some_and(truthy)
                    && proto.as_str() != Some("http")
                {
                    return Err(err(format!("{rw}: idempotent: true only on an http proxy")));
                }
                if kind == "proxies"
                    && proto.as_str() != Some("http")
                    && ["errors", "if_header"]
                        .iter()
                        .any(|k| obj_get(r, k).is_some())
                {
                    return Err(err(format!(
                        "{rw}: errors: and if_header: only on an http proxy"
                    )));
                }
                if let Some(h) = obj_get(r, "if_header") {
                    if !matches!(h, Value::String(x) if pyre::fullmatch("[A-Za-z0-9-]+", x)) {
                        return Err(err(format!(
                            "{rw}: if_header: a header's name (such as If-Match)"
                        )));
                    }
                }
                if obj_get(r, "idempotent").is_some_and(truthy)
                    && !obj_get(e, "idempotency").is_some_and(truthy)
                {
                    return Err(err(format!(
                        "{rw}: idempotent: true needs the fake's idempotency: (where the key is)"
                    )));
                }
                validate_objects(r, &rw)?;
                validate_route_errors(r, &rw)?;
                let wh_ = obj_get(r, "webhook").cloned().unwrap_or(Value::Null);
                if !wh_.is_null() {
                    let hw = format!("{rw}.webhook");
                    if !wh_.is_object() {
                        return Err(err(format!("{hw}: must be a mapping")));
                    }
                    unknown(&wh_, KNOWN_HOOK, &hw)?;
                    let url = need(&wh_, "url", &hw, Typ::Str)?;
                    if !pyre::fullmatch(&format!(r"http://{host_re}:\d+/\S*"), &str_of(&url)) {
                        return Err(err(format!(
                            "{hw}: url must be http://<{where_kind}>:<port>/<path>"
                        )));
                    }
                    let mut texts: Vec<Value> = vec![
                        obj_get(&wh_, "body")
                            .filter(|b| truthy(b))
                            .cloned()
                            .unwrap_or(Value::String(String::new())),
                        wh_["url"].clone(),
                    ];
                    match obj_get(&wh_, "headers") {
                        Some(h) if truthy(h) => match h {
                            Value::Object(o) => texts.extend(o.values().cloned()),
                            _ => return Err(crash("webhook headers has no .values()")),
                        },
                        _ => {}
                    }
                    for t in &texts {
                        let found = pyre::findall1(
                            r#"\{(seq|ref|idem|fake|route|json|header|query|path|form|pb)(?::[^{}"]*)?\}"#,
                            &str_of(t),
                        );
                        let mut bad: Vec<String> = found
                            .into_iter()
                            .filter(|x| !HOOK_VARS.contains(&x.as_str()))
                            .collect();
                        bad.sort();
                        if let Some(b) = bad.first() {
                            let mut hv: Vec<&str> = HOOK_VARS.to_vec();
                            hv.sort();
                            return Err(err(format!(
                                "{}: {{{}:...}}: a webhook may use only {{{}}} (it can be re-sent after a power cut, without the request)",
                                hw,
                                b,
                                hv.join("} {")
                            )));
                        }
                    }
                    for k in ["delay_ms", "retries"] {
                        if let Some(v) = obj_get(&wh_, k) {
                            if !is_int(v) || py::int_of(v).unwrap_or(0) < 0 {
                                return Err(err(format!("{hw}: {k} is a whole number >= 0")));
                            }
                        }
                    }
                    validate_sign(&wh_, &hw)?;
                }
            }
        }
    }
    Ok(())
}

/// A fake route's `save:` (key and fields, templates) and `load:` (a template): hydo-world's
/// objects (hydo/crates/hydo-world/src/objects.rs).
fn validate_objects(r: &Value, rw: &str) -> R<()> {
    if let Some(s) = obj_get(r, "save") {
        let sw = format!("{rw}.save");
        if !s.is_object() {
            return Err(err(format!("{sw}: must be a mapping (key: and fields:)")));
        }
        unknown(s, KNOWN_SAVE, &sw)?;
        match obj_get(s, "key") {
            Some(Value::String(k)) if !k.is_empty() => {}
            _ => {
                return Err(err(format!(
                    "{sw}: key: the object's key, a template (e.g. 'pi_{{seq}}' or '{{path:id}}')"
                )))
            }
        }
        if let Some(f) = obj_get(s, "fields") {
            let Value::Object(o) = f else {
                return Err(err(format!("{sw}.fields: a mapping of field: template")));
            };
            for (k, x) in o {
                if pyre::match_dollar(r"[A-Za-z_][A-Za-z0-9_.-]*", k).is_none() {
                    return Err(err(format!(
                        "{sw}.fields: field name {}: letters, digits, _ . -",
                        repr_str(k)
                    )));
                }
                if !(x.is_string() || x.is_i64() || x.is_u64()) {
                    return Err(err(format!("{sw}.fields.{k}: a string (a template)")));
                }
            }
        }
    }
    if let Some(l) = obj_get(r, "load") {
        if !matches!(l, Value::String(s) if !s.is_empty()) {
            return Err(err(format!(
                "{rw}: load: the key of the object the request is about, a template (e.g. '{{path:id}}')"
            )));
        }
    }
    Ok(())
}

/// A fake route's `errors:` (Milestone 249): the answer body of an `H=` rule `status=<code>`,
/// by status (`'404'`), class (`'5XX'`) or `default`; each a template, as `body:`.
fn validate_route_errors(r: &Value, rw: &str) -> R<()> {
    let Some(e) = obj_get(r, "errors") else {
        return Ok(());
    };
    let ew = format!("{rw}.errors");
    let Value::Object(o) = e else {
        return Err(err(format!(
            "{ew}: a mapping of status: body ('404', '5XX' or default, each an answer template)"
        )));
    };
    for (k, b) in o {
        if !pyre::fullmatch("[1-5][0-9][0-9]|[1-5]XX|default", k) {
            return Err(err(format!(
                "{}: {}: a status (such as '404'), a class ('4XX', '5XX') or default",
                ew,
                repr_str(k)
            )));
        }
        if !b.is_string() {
            return Err(err(format!(
                "{ew}.{k}: the answer body, a string (a template)"
            )));
        }
    }
    Ok(())
}

/// A webhook's `sign:` (hydo/crates/hydo-world/src/sign.rs).
fn validate_sign(wh: &Value, hw: &str) -> R<()> {
    let Some(s) = obj_get(wh, "sign") else {
        return Ok(());
    };
    let sw = format!("{hw}.sign");
    if !s.is_object() {
        return Err(err(format!("{sw}: must be a mapping (header:, secret:)")));
    }
    unknown(s, KNOWN_SIGN, &sw)?;
    match obj_get(s, "header") {
        Some(Value::String(h)) if pyre::match_dollar("[A-Za-z0-9-]+", h).is_some() => {}
        _ => return Err(err(format!("{sw}: header: the header's name"))),
    }
    match obj_get(s, "secret") {
        Some(Value::String(x)) if !x.is_empty() => {}
        _ => return Err(err(format!("{sw}: secret: the endpoint secret (a string)"))),
    }
    for k in ["payload", "value"] {
        if let Some(x) = obj_get(s, k) {
            if !x.is_string() {
                return Err(err(format!("{sw}: {k}: a string (a template)")));
            }
        }
    }
    if let Some(Value::String(v)) = obj_get(s, "value") {
        if !v.contains("{hmac}") {
            return Err(err(format!("{sw}: value: must contain {{hmac}}")));
        }
    }
    if let Some(e) = obj_get(s, "encoding") {
        if !in_strs(e, &["hex", "base64"]) {
            return Err(err(format!(
                "{sw}: encoding: hex or base64 (got {})",
                repr(e)
            )));
        }
    }
    Ok(())
}

fn ere(v: &Value, wh: &str) -> R<()> {
    match v {
        Value::String(s) if !s.is_empty() && !s.contains('\n') && !s.contains('\t') => {
            if let Err(e) = rx::check(s) {
                return Err(err(format!(
                    "{}: {} is not a regular expression ({}); POSIX ERE, as busybox awk reads it",
                    wh,
                    repr_str(s),
                    e
                )));
            }
            Ok(())
        }
        _ => Err(err(format!(
            "{wh}: a non-empty regular expression on one line, without tabs"
        ))),
    }
}

fn validate_errors(m: &mut Value) -> R<()> {
    let e = obj_get(m, "errors").cloned().unwrap_or(Value::Null);
    let svcs = iter_of(&m["services"])?;
    if e.is_null() || eq(&e, &Value::Bool(false)) {
        for (i, s) in svcs.iter().enumerate() {
            if has(s, "errors")? {
                return Err(err(format!(
                    "services[{i}].errors: needs the top-level errors: (which turns error logs as findings on; `errors: true` takes every default)"
                )));
            }
        }
        return Ok(());
    }
    let e = if e == Value::Bool(true) {
        m["errors"] = Value::Object(Map::new());
        Value::Object(Map::new())
    } else {
        e
    };
    if !e.is_object() {
        return Err(err("errors: true, or a mapping (level, max, services)"));
    }
    unknown(&e, KNOWN_ERRORS_TOP, "errors")?;
    let lvl = obj_get(&e, "level")
        .cloned()
        .unwrap_or(Value::String("error".into()));
    if !in_strs(&lvl, &["error", "warning"])
        && !str_of(obj_get(&e, "level").unwrap_or(&Value::Null)).contains("{{")
    {
        return Err(err(
            "errors.level: error (the default) or warning (also warning-level lines)",
        ));
    }
    let mx = obj_get(&e, "max")
        .cloned()
        .unwrap_or(Value::Number(40.into()));
    if !int_in(&mx, 1, 200) {
        return Err(err(
            "errors.max: the most error kinds one boot prints, 1..200 (default 40)",
        ));
    }
    let mut names = Vec::new();
    for s in &svcs {
        names.push(index(s, "name")?.clone());
    }
    if let Some(cov) = obj_get(&e, "services") {
        if !cov.is_null() {
            let ok = match cov {
                Value::Array(cs) => cs.iter().all(|c| py::contains(&names, c)),
                _ => false,
            };
            if !ok {
                return Err(err(
                    "errors.services: a list of service names (default: every service)",
                ));
            }
        }
    }
    for (i, s) in svcs.iter().enumerate() {
        let se = obj_get(s, "errors").cloned().unwrap_or(Value::Null);
        if se.is_null() {
            continue;
        }
        let wh = format!("services[{i}].errors");
        if !se.is_object() {
            return Err(err(format!(
                "{wh}: a mapping (format, level, match, ignore, files, normalize, off)"
            )));
        }
        unknown(&se, KNOWN_ERRORS_SVC, &wh)?;
        let fmt = obj_get(&se, "format")
            .cloned()
            .unwrap_or(Value::String("auto".into()));
        if !in_strs(&fmt, ERR_FORMATS) {
            return Err(err(format!(
                "{}: format must be one of {}",
                wh,
                ERR_FORMATS.join(", ")
            )));
        }
        let lv = obj_get(&se, "level")
            .cloned()
            .unwrap_or_else(|| lvl.clone());
        if !in_strs(&lv, &["error", "warning"]) && !str_of(&lv).contains("{{") {
            return Err(err(format!("{wh}: level: error or warning")));
        }
        for k in ["match", "ignore"] {
            if let Some(v) = obj_get(&se, k) {
                ere(v, &format!("{wh}.{k}"))?;
            }
        }
        if obj_get(&se, "format") == Some(&Value::String("none".into()))
            && obj_get(&se, "match").is_none()
        {
            return Err(err(format!(
                "{wh}: format: none needs match: (otherwise no line is an error)"
            )));
        }
        let fs = match obj_get(&se, "files") {
            Some(x) if truthy(x) => x.clone(),
            _ => Value::Array(Vec::new()),
        };
        let files_ok = match &fs {
            Value::Array(xs) => xs.iter().all(|f| match f {
                Value::String(s) => s.starts_with('/') && !pyre::search(r#"[\s'"$`\\]"#, s),
                _ => false,
            }),
            _ => false,
        };
        if !files_ok {
            return Err(err(format!(
                "{wh}.files: absolute paths of log files the service writes (no spaces or quotes)"
            )));
        }
        for (j, r) in or_iter(obj_get(&se, "normalize"))?.iter().enumerate() {
            let w = format!("{wh}.normalize[{j}]");
            match r {
                Value::String(_) => ere(r, &w)?,
                Value::Object(o)
                    if o.keys()
                        .all(|k| ["pattern", "replace", "description"].contains(&k.as_str()))
                        && o.contains_key("pattern") =>
                {
                    ere(&o["pattern"], &format!("{w}.pattern"))?;
                    let rep = str_of(o.get("replace").unwrap_or(&Value::String(String::new())));
                    if rep.contains('\t') || rep.contains('\n') {
                        return Err(err(format!("{w}.replace: one line, no tabs")));
                    }
                }
                _ => {
                    return Err(err(format!(
                        "{w}: a regular expression (replaced by *), or {{pattern, replace}}"
                    )))
                }
            }
        }
        if let Some(off) = obj_get(&se, "off") {
            if !off.is_boolean() {
                return Err(err(format!("{wh}.off: true or false")));
            }
        }
    }
    Ok(())
}

/// Milestone 519 (tentative number): `guest.cpu: v3` names x86_64's AVX and AVX2, which an
/// arm64 guest has no use for. `hydo compose` writes it for an image that needs AVX on x86_64
/// (MongoDB 5.0 and later), and the same hydo.yaml builds for both architectures, so an arm64
/// build drops the setting with a warning instead of refusing the manifest (before, `hydo build`
/// on the Mac refused every imported MongoDB). The image is then the one without the setting.
pub fn drop_x86_cpu(m: &mut Value, arch: &str, warnings: &mut Vec<String>) {
    if arch != "arm64" {
        return;
    }
    let Some(g) = m.get_mut("guest").and_then(Value::as_object_mut) else {
        return;
    };
    if g.get("cpu") == Some(&Value::String("v3".into())) {
        g.remove("cpu");
        warnings.push(format!(
            "guest.cpu: v3 (AVX/AVX2) is an x86_64 setting: the --arch {arch} build leaves it out"
        ));
    }
}

/// `check_ram_arch(m, arch)`.
pub fn check_ram_arch(m: &Value, arch: &str) -> R<()> {
    let guest = or_map(obj_get(m, "guest"));
    let r = get(&guest, "ram_mib")?
        .cloned()
        .unwrap_or(Value::Number(1024.into()));
    let max = match arch {
        "x86_64" => Some(RAM_MIB_MAX_X86),
        "arm64" => Some(RAM_MIB_MAX_ARM),
        _ => None,
    };
    if let Some(max) = max {
        let ri = py::num_of(&r).ok_or_else(|| crash("'>' not supported for guest.ram_mib"))?;
        if ri > max as f64 {
            return Err(err(format!(
                "guest.ram_mib: {} MiB is more than --arch {} runs (at most {})",
                d(&r),
                arch,
                max
            )));
        }
    }
    // Milestone 372: hydo-clock reads and writes x86_64 registers; the arm64 build is not made
    if arch != "x86_64" {
        for s in or_iter(obj_get(m, "services"))? {
            if obj_get(&s, "clock").is_some() {
                return Err(err(format!(
                    "services: {}: clock: own is an x86_64 option for now; --arch {arch} cannot \
                     use it",
                    str_of(index(&s, "name")?)
                )));
            }
        }
    }
    Ok(())
}

/// `service_order(svcs)`: manifest order, moved only as much as depends_on requires.
pub fn service_order(svcs: &Value) -> R<Vec<String>> {
    let list = iter_of(svcs)?;
    let mut names = Vec::new();
    let mut deps: Vec<(String, Vec<String>)> = Vec::new();
    for s in &list {
        let n = str_of(index(s, "name")?);
        let ds = or_iter(obj_get(s, "depends_on"))?
            .iter()
            .map(str_of)
            .collect();
        names.push(n.clone());
        deps.push((n, ds));
    }
    let mut out: Vec<String> = Vec::new();
    let mut temp: Vec<String> = Vec::new();
    fn visit(
        n: &str,
        deps: &[(String, Vec<String>)],
        out: &mut Vec<String>,
        temp: &mut Vec<String>,
    ) -> R<()> {
        if out.iter().any(|x| x == n) {
            return Ok(());
        }
        if temp.iter().any(|x| x == n) {
            return Err(err(format!(
                "services: depends_on has a cycle through {}",
                repr_str(n)
            )));
        }
        temp.push(n.to_string());
        let ds = deps
            .iter()
            .rev()
            .find(|(k, _)| k == n)
            .map(|(_, d)| d.clone())
            .ok_or_else(|| crash(format!("KeyError: {}", repr_str(n))))?;
        for d in &ds {
            visit(d, deps, out, temp)?;
        }
        temp.retain(|x| x != n);
        out.push(n.to_string());
        Ok(())
    }
    for n in &names {
        visit(n, &deps, &mut out, &mut temp)?;
    }
    Ok(out)
}

/// `apply_params(m, overrides)`: removes `params:` from m, substitutes `{{name}}` in every string
/// value, and returns the effective values in declaration order.
pub fn apply_params(m: &mut Value, overrides: &[(String, String)]) -> R<Vec<(String, String)>> {
    let obj = m
        .as_object_mut()
        .ok_or_else(|| err("the manifest must be a mapping"))?;
    let params = obj.shift_remove("params").unwrap_or(Value::Null);
    let params = if truthy(&params) {
        params
    } else {
        Value::Object(Map::new())
    };
    let Value::Object(pm) = params else {
        return Err(err("params: must be a mapping of name: default value"));
    };
    let mut vals: Vec<(String, String)> = Vec::new();
    for (k, v) in &pm {
        if !pyre::fullmatch("[A-Za-z_][A-Za-z0-9_]*", k) {
            return Err(err(format!(
                "params: name {}: letters, digits and '_' only",
                repr_str(k)
            )));
        }
        let s = if v.is_null() {
            String::new()
        } else {
            str_of(v)
        };
        match vals.iter_mut().find(|(n, _)| n == k) {
            Some(e) => e.1 = s,
            None => vals.push((k.clone(), s)),
        }
    }
    // configs: names declared parameters, with their defaults (Milestone 299)
    crate::configs::check_params(obj.get("configs"), &vals)?;
    for (k, v) in overrides {
        match vals.iter_mut().find(|(n, _)| n == k) {
            Some(e) => e.1 = v.clone(),
            None => {
                let mut ks: Vec<&str> = vals.iter().map(|(n, _)| n.as_str()).collect();
                ks.sort();
                let list = if ks.is_empty() {
                    "none".to_string()
                } else {
                    ks.join(", ")
                };
                return Err(err(format!(
                    "--set {}: the manifest declares no parameter {} (params: {})",
                    k,
                    repr_str(k),
                    list
                )));
            }
        }
    }
    fn sub(x: &Value, wh: &str, vals: &[(String, String)]) -> R<Value> {
        match x {
            Value::String(s) => {
                let re = regex::Regex::new(r"\{\{([A-Za-z_][A-Za-z0-9_]*)\}\}").unwrap();
                let mut out = String::new();
                let mut last = 0;
                for c in re.captures_iter(s) {
                    let all = c.get(0).unwrap();
                    let name = c.get(1).unwrap().as_str();
                    let Some((_, v)) = vals.iter().find(|(n, _)| n == name) else {
                        return Err(err(format!(
                            "{wh}: {{{{{name}}}}} is not a declared parameter"
                        )));
                    };
                    out.push_str(&s[last..all.start()]);
                    out.push_str(v);
                    last = all.end();
                }
                out.push_str(&s[last..]);
                Ok(Value::String(out))
            }
            Value::Array(a) => {
                let mut out = Vec::new();
                for (i, y) in a.iter().enumerate() {
                    out.push(sub(y, &format!("{wh}[{i}]"), vals)?);
                }
                Ok(Value::Array(out))
            }
            Value::Object(o) => {
                let mut out = Map::new();
                for (k, y) in o {
                    out.insert(k.clone(), sub(y, &format!("{wh}.{k}"), vals)?);
                }
                Ok(Value::Object(out))
            }
            other => Ok(other.clone()),
        }
    }
    let keys: Vec<String> = obj.keys().cloned().collect();
    for k in keys {
        let mut v = sub(&obj[&k], &k, &vals)?;
        // Milestone 400: one manifest for several explorations
        match k.as_str() {
            "faults" => v = param_kinds(&obj[&k], v),
            "checks" => drop_empty_claims(&obj[&k], &mut v),
            _ => {}
        }
        obj.insert(k, v);
    }
    Ok(vals)
}

/// Whether a value of the manifest as written names a parameter (`{{name}}`).
fn names_param(v: &Value) -> bool {
    v.as_str().is_some_and(|s| s.contains("{{"))
}

/// `faults:` with its parameters applied (Milestone 400): an item that names a parameter is the
/// parameter's value read as a list of kinds, split at commas and blanks, so a parameter may name
/// one kind, several (`clock,corrupt`) or none (the empty value leaves the item out). Items
/// written as kinds stay as they are.
fn param_kinds(written: &Value, applied: Value) -> Value {
    let (Value::Array(w), Value::Array(a)) = (written, &applied) else {
        return applied;
    };
    let mut out = Vec::new();
    for (x, y) in w.iter().zip(a) {
        match y.as_str() {
            Some(s) if names_param(x) => out.extend(
                s.split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|k| !k.is_empty())
                    .map(|k| Value::String(k.to_string())),
            ),
            _ => out.push(y.clone()),
        }
    }
    Value::Array(out)
}

/// A check's claim that names a parameter whose value is empty is left out (Milestone 400), as
/// if the claim were not written: `after_ack: "{{afterack}}"` with `afterack=` claims nothing.
fn drop_empty_claims(written: &Value, applied: &mut Value) {
    let (Value::Array(w), Value::Array(a)) = (written, applied) else {
        return;
    };
    for (x, y) in w.iter().zip(a.iter_mut()) {
        let (Some(wc), Some(Value::Object(ac))) = (
            x.get("claims").and_then(Value::as_object),
            y.get_mut("claims"),
        ) else {
            continue;
        };
        for (k, v) in wc {
            if names_param(v) && ac.get(k).and_then(Value::as_str) == Some("") {
                ac.shift_remove(k);
            }
        }
    }
}

/// `guest.disks` (Milestone 263, docs/design/devices.md): 1 to 4 added disks.
fn guest_disks(d: &Value) -> Result<(), ManifestError> {
    let Some(list) = d.as_array().filter(|l| (1..=4).contains(&l.len())) else {
        return Err(err(format!(
            "guest.disks: a list of 1 to 4 disks, each with name, size_mib and cache (got {})",
            repr(d)
        )));
    };
    let mut names: Vec<&str> = Vec::new();
    for (i, x) in list.iter().enumerate() {
        let w = format!("guest.disks[{i}]");
        let Some(o) = x.as_object() else {
            return Err(err(format!(
                "{w}: a mapping with name, size_mib and cache (got {})",
                repr(x)
            )));
        };
        for k in o.keys() {
            if !["name", "size_mib", "cache", "description"].contains(&k.as_str()) {
                return Err(err(format!(
                    "{w}: unknown key {k} (name, size_mib, cache, description)"
                )));
            }
        }
        let name = o.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let ok_name = name.len() <= 16
            && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !ok_name {
            return Err(err(format!(
                "{w}.name: a letter, then letters, digits and -, at most 16 bytes (got {})",
                repr(o.get("name").unwrap_or(&Value::Null))
            )));
        }
        if names.contains(&name) {
            return Err(err(format!("{w}.name: {name} is named twice")));
        }
        names.push(name);
        let sz = o.get("size_mib").unwrap_or(&Value::Null);
        if !int_in(sz, 1, 4096) {
            return Err(err(format!(
                "{w}.size_mib: whole MiB in [1, 4096] (got {})",
                repr(sz)
            )));
        }
        if let Some(c) = o.get("cache") {
            if !in_strs(c, &["volatile", "none"]) {
                return Err(err(format!(
                    "{w}.cache: volatile (writes wait in the disk's cache until a flush of that disk; the default) or none (every write is durable at once) (got {})",
                    repr(c)
                )));
            }
        }
    }
    Ok(())
}

/// `client:` (Milestone 409): `partition` is true or false, `files` is a list of entries with
/// src and an absolute dst, as root.files, and needs `partition: true`.
fn client_section(m: &Value) -> R<()> {
    let Some(c) = obj_get(m, "client") else {
        return Ok(());
    };
    if c.is_null() {
        return Ok(());
    }
    if !c.is_object() {
        return Err(err("client: must be a mapping (partition: true, files:)"));
    }
    unknown(c, KNOWN_CLIENT, "client")?;
    let on = match obj_get(c, "partition") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(err("client.partition: must be true or false")),
    };
    let files = match obj_get(c, "files") {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(err("client.files: must be a list of {src, dst, mode}")),
    };
    if !files.is_empty() && !on {
        return Err(err(
            "client.files: needs client.partition: true (the files go on the client's partition)",
        ));
    }
    for (i, e) in files.iter().enumerate() {
        let wh = format!("client.files[{i}]");
        let Some(o) = e.as_object() else {
            return Err(err(format!("{wh}: a mapping with src and dst")));
        };
        unknown(e, &["src", "dst", "mode"], &wh)?;
        let (Some(Value::String(src)), Some(Value::String(dst))) = (o.get("src"), o.get("dst"))
        else {
            return Err(err(format!("{wh}: needs src and dst (strings)")));
        };
        if src.is_empty() {
            return Err(err(format!("{wh}: src is empty")));
        }
        if !dst.starts_with('/')
            || dst.split('/').any(|p| p == "..")
            || dst.trim_end_matches('/') == "/hydo"
            || dst == "/"
        {
            return Err(err(format!(
                "{wh}: dst {} must be an absolute path of a file (not /, /hydo, or with ..)",
                repr(&Value::String(dst.clone()))
            )));
        }
        if dst.starts_with("/hydo/.") {
            return Err(err(format!(
                "{wh}: dst {dst}: the names under /hydo/ that start with a dot are hydo's own"
            )));
        }
        if let Some(md) = o.get("mode") {
            let ok = md
                .as_str()
                .is_some_and(|t| !t.is_empty() && t.chars().all(|ch| ('0'..='7').contains(&ch)));
            if !ok {
                return Err(err(format!(
                    "{wh}: mode must be octal text such as \"0755\""
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Milestone 400: `faults:` and a check's claims from build parameters.
    #[test]
    fn faults_and_claims_take_parameters() {
        let doc = || {
            json!({
                "params": {"more": "clock,corrupt", "clk": "clock", "ack": ""},
                "faults": ["kill", "{{more}}", "pause"],
                "checks": [{"id": "q", "type": "messages", "history": "h",
                            "claims": {"delivery": "at-least-once", "after_ack": "{{ack}}"}},
                           {"id": "plain", "cmd": "true"}],
            })
        };
        let mut m = doc();
        apply_params(&mut m, &[]).unwrap();
        assert_eq!(m["faults"], json!(["kill", "clock", "corrupt", "pause"]));
        // an empty claim from a parameter is not written
        assert_eq!(
            m["checks"][0]["claims"],
            json!({"delivery": "at-least-once"})
        );
        assert_eq!(m["checks"][1], json!({"id": "plain", "cmd": "true"}));
        let mut m = doc();
        apply_params(
            &mut m,
            &[
                ("more".into(), "".into()),
                ("ack".into(), "no-redelivery".into()),
            ],
        )
        .unwrap();
        assert_eq!(m["faults"], json!(["kill", "pause"]));
        assert_eq!(m["checks"][0]["claims"]["after_ack"], "no-redelivery");
        // a kind written as itself stays; an empty value written by hand is not a parameter's
        let mut m = json!({"params": {"x": "1"}, "faults": ["kill", ""],
                           "checks": [{"claims": {"after_ack": ""}}]});
        apply_params(&mut m, &[]).unwrap();
        assert_eq!(m["faults"], json!(["kill", ""]));
        assert_eq!(m["checks"][0]["claims"], json!({"after_ack": ""}));
    }

    /// A bridge project with one service on 10.89.0.11:443, and these fakes and proxies.
    fn project(fakes: Value, proxies: Value, svc: Value) -> Value {
        let mut s = json!({"name": "web", "cmd": "/bin/web", "ready": "true", "port": 443,
                           "addr": "10.89.0.11"});
        if let (Some(o), Value::Object(extra)) = (s.as_object_mut(), svc) {
            o.extend(extra);
        }
        json!({"name": "p", "network": "bridge", "services": [s],
               "workload": {"steps": 1, "run": "true"},
               "invariants": [{"id": "ok", "cmd": "true"}],
               "fakes": fakes, "proxies": proxies})
    }

    fn fake(name: &str, port: i64, tls: Value) -> Value {
        json!({"name": name, "port": port, "tls": tls, "routes": [{"name": "r", "path": "/"}]})
    }

    fn check(m: Value) -> Result<(), String> {
        let mut m = m;
        validate(&mut m).map_err(|e| e.message)
    }

    #[test]
    fn tls_accepted() {
        // two fakes share 10.89.0.1:443 (told apart by name), a third has its own port
        check(project(
            json!([
                fake("a", 9101, json!({"hosts": ["api.a.example"]})),
                fake(
                    "b",
                    9102,
                    json!({"hosts": ["api.b.example", "b.example"], "port": 443})
                ),
                fake("c", 9103, json!({"hosts": ["c.example"], "port": 8443})),
            ]),
            json!([{"name": "front", "port": 9200, "protocol": "tcp", "service": "web",
                    "tls": {"hosts": ["web.example"], "port": 9443}}]),
            json!({}),
        ))
        .unwrap();
    }

    #[test]
    fn tls_refusals() {
        let cases = [
            (
                json!("api.a.example"),
                "fakes[0].tls: a mapping {hosts: [<host name>, ...], port: <default 443>}",
            ),
            (
                json!({"port": 443}),
                "fakes[0].tls: hosts: a list of the host names the system calls (e.g. [api.stripe.com])",
            ),
            (
                json!({"hosts": []}),
                "fakes[0].tls: hosts: a list of the host names the system calls (e.g. [api.stripe.com])",
            ),
            (
                json!({"hosts": ["API.example"]}),
                "fakes[0].tls: hosts: 'API.example' is not a host name (lower-case letters, digits, '-' and '.'; no wildcard)",
            ),
            (
                json!({"hosts": ["*.example"]}),
                "fakes[0].tls: hosts: '*.example' is not a host name (lower-case letters, digits, '-' and '.'; no wildcard)",
            ),
            (
                json!({"hosts": ["web"]}),
                "fakes[0].tls: hosts: 'web' is already the name of a service or of another tls: endpoint",
            ),
            (
                json!({"hosts": ["a.example"], "port": 0}),
                "fakes[0].tls: port: a TCP port number (default 443)",
            ),
            (
                json!({"hosts": ["a.example"], "bogus": 1}),
                "fakes[0].tls: unknown field(s) bogus (known: description, hosts, port)",
            ),
        ];
        for (tls, want) in cases {
            assert_eq!(
                check(project(json!([fake("a", 9101, tls)]), json!([]), json!({}))).unwrap_err(),
                want
            );
        }
        // the same host name twice
        assert_eq!(
            check(project(
                json!([
                    fake("a", 9101, json!({"hosts": ["x.example"]})),
                    fake("b", 9102, json!({"hosts": ["x.example"]})),
                ]),
                json!([]),
                json!({})
            ))
            .unwrap_err(),
            "fakes[1].tls: hosts: 'x.example' is already the name of a service or of another tls: endpoint"
        );
        // a TLS port on another fake's plain port, and a plain port on an earlier TLS listener
        assert_eq!(
            check(project(
                json!([
                    fake("a", 9101, json!({"hosts": ["x.example"]})),
                    fake("b", 9102, json!({"hosts": ["y.example"], "port": 9101})),
                ]),
                json!([]),
                json!({})
            ))
            .unwrap_err(),
            "fakes[1].tls: 10.89.0.1:9101 is already used by fake a"
        );
        assert_eq!(
            check(project(
                json!([
                    fake("a", 9101, json!({"hosts": ["x.example"]})),
                    {"name": "b", "port": 443, "routes": [{"name": "r", "path": "/"}]},
                ]),
                json!([]),
                json!({})
            ))
            .unwrap_err(),
            "fakes[1]: 10.89.0.1:443 is already used by the tls: listener of fake a"
        );
    }

    #[test]
    fn writable_is_a_boolean() {
        check(project(json!([]), json!([]), json!({"writable": false}))).unwrap();
        check(project(
            json!([]),
            json!([]),
            json!({"writable": "overlay"}),
        ))
        .unwrap();
        assert_eq!(
            check(project(json!([]), json!([]), json!({"writable": "yes"}))).unwrap_err(),
            "services[0]: writable: must be true, false or overlay (a writable layer on the data \
             disk that keeps only the changes)"
        );
    }

    #[test]
    fn drop_is_a_list_of_paths_of_an_image_service() {
        let img = |d: Value| json!({"image": "img.tar", "drop": d});
        check(project(
            json!([]),
            json!([]),
            img(json!(["/root/.cache", "/usr/include"])),
        ))
        .unwrap();
        for bad in [json!("/x"), json!(["x"]), json!(["/"]), json!(["/a/../b"])] {
            assert!(check(project(json!([]), json!([]), img(bad)))
                .unwrap_err()
                .starts_with("services[0]: drop: must be a list of absolute paths"),);
        }
        assert_eq!(
            check(project(json!([]), json!([]), json!({"drop": ["/x"]}))).unwrap_err(),
            "services[0]: drop: is for an image service (one with image:)"
        );
    }

    /// Milestone 443 (tentative number): `pid_namespace:` is a boolean of an image service, and
    /// it brings its own parent, so `own_parent: false` cannot go with it.
    #[test]
    fn pid_namespace_is_a_boolean_of_an_image_service() {
        let img = |extra: Value| {
            let mut s = json!({"image": "img.tar"});
            for (k, v) in extra.as_object().unwrap() {
                s[k] = v.clone();
            }
            s
        };
        check(project(
            json!([]),
            json!([]),
            img(json!({"pid_namespace": true})),
        ))
        .unwrap();
        check(project(
            json!([]),
            json!([]),
            img(json!({"pid_namespace": true, "own_parent": true})),
        ))
        .unwrap();
        assert_eq!(
            check(project(
                json!([]),
                json!([]),
                img(json!({"pid_namespace": "yes"}))
            ))
            .unwrap_err(),
            "services[0]: pid_namespace: must be true or false"
        );
        assert_eq!(
            check(project(
                json!([]),
                json!([]),
                json!({"pid_namespace": true})
            ))
            .unwrap_err(),
            "services[0]: pid_namespace: is for an image service (image:)"
        );
        assert!(check(project(
            json!([]),
            json!([]),
            img(json!({"pid_namespace": true, "own_parent": false})),
        ))
        .unwrap_err()
        .contains("own_parent: false cannot go with it"));
    }
}
