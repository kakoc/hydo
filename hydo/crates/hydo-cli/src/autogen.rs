//! The generator of `hydo onboard --auto` (docs/design/auto-onboard.md): from the `hydo.yaml`
//! that `hydo compose` wrote and the repository's own files, it writes the plan of the ready-made
//! client `hydo-drive` (`workload/helper_drive.conf`), the commands and checks that call it, and
//! the manifest's workload, `test:`, `checks:` and `errors:` in place of the import's TODO
//! placeholders.
//!
//! A service gets a resource of the plan, in this order of sources:
//! 1. its image: a Redis-compatible store (Redis, Valkey, KeyDB, Dragonfly, Garnet, Redict) or a
//!    known HTTP API (Meilisearch). A store whose command line syncs each write (`appendfsync
//!    always`, `--aof-commit-wait`) acknowledges with the write's answer, any other with the
//!    answer of `SAVE`; a replica (`--replicaof`, `--slaveof`) is checked against its primary;
//! 2. the repository's OpenAPI description (`openapi.*`, `swagger.*`, in 3.0 or 3.1): a
//!    collection with a create and a read by id;
//! 3. `hydo rules scan --kind writes`: a POST route of class `data`, with a read guessed at
//!    `<path>/{id}` and a body guessed from common field names (`guess`, so the trial write of
//!    `hydo-drive init` says plainly when the guess is wrong).
//!
//! A service of none of them gets no resource, and the generator names it.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// One service of the imported manifest.
#[derive(Debug, Clone, Default)]
pub struct Svc {
    pub name: String,
    pub image: String,
    pub cmd: Vec<String>,
    pub env: Vec<(String, String)>,
    pub addr: Option<String>,
    pub port: Option<u16>,
}

/// What the generator wrote.
#[derive(Debug, Default)]
pub struct Generated {
    /// `workload/helper_drive.conf`.
    pub plan: String,
    /// Other files under hydo/: (path, text).
    pub files: Vec<(String, String)>,
    /// The new hydo.yaml.
    pub manifest: String,
    /// One line per service: which resource it got and why, or why none.
    pub said: Vec<String>,
    /// Set when no service got a resource: the one line that says what a person must add. The
    /// plan then holds a commented example, and the rest is written as for a full plan.
    pub needs: Option<String>,
}

/// The line of `--auto` when the plan names no resource.
pub const NEEDS_RESOURCE: &str = "no service has an API that hydo-drive can write to by itself (no Redis-compatible store, no known HTTP API, no OpenAPI description and no write route that the scan reads). Add a `resource` with its `write` and `read` lines to hydo/workload/helper_drive.conf (the commented example there; hydo/onboard/MANIFEST.md, \"A client without code\"), then run `hydo onboard --auto` again";

/// A plan names a resource.
pub fn plan_has_resource(plan: &str) -> bool {
    plan.lines().any(|l| l.starts_with("resource "))
}

const REDIS_IMAGES: &[&str] = &["redis", "valkey", "keydb", "dragonfly", "garnet", "redict"];

fn str_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The services of a manifest's text.
pub fn services(text: &str) -> Result<Vec<Svc>, String> {
    let v = hydo_manifest::yaml::parse_yaml(text, "hydo.yaml").map_err(|e| e.message)?;
    let mut o = Vec::new();
    for s in v
        .get("services")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let name = s.get("name").and_then(str_of).unwrap_or_default();
        let image = s
            .get("image_ref")
            .and_then(str_of)
            .or_else(|| s.get("image").and_then(str_of))
            .unwrap_or_default();
        let cmd = match s.get("cmd") {
            Some(Value::Array(a)) => a.iter().filter_map(str_of).collect(),
            Some(Value::String(c)) => c.split_whitespace().map(str::to_string).collect(),
            _ => Vec::new(),
        };
        let env = match s.get("env") {
            Some(Value::Object(m)) => m
                .iter()
                .filter_map(|(k, v)| str_of(v).map(|v| (k.clone(), v)))
                .collect(),
            _ => Vec::new(),
        };
        let port = s.get("port").and_then(Value::as_u64).map(|p| p as u16);
        o.push(Svc {
            name,
            image,
            cmd,
            env,
            addr: s.get("addr").and_then(str_of),
            port,
        });
    }
    Ok(o)
}

fn image_name(image: &str) -> String {
    // ghcr.io/dragonflydb/dragonfly:v2.1.0@sha256:... -> dragonfly
    let no_digest = image.split('@').next().unwrap_or(image);
    let last = no_digest.rsplit('/').next().unwrap_or(no_digest);
    last.split(':').next().unwrap_or(last).to_ascii_lowercase()
}

/// The value of a command-line option: `--opt v`, `--opt=v`, or `opt v` (a config line).
fn opt(cmd: &[String], names: &[&str]) -> Option<String> {
    for (i, a) in cmd.iter().enumerate() {
        for n in names {
            if a == n {
                return cmd.get(i + 1).cloned();
            }
            if let Some(v) = a.strip_prefix(&format!("{n}=")) {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn host_of(s: &Svc) -> String {
    s.addr.clone().unwrap_or_else(|| "127.0.0.1".to_string())
}

/// A Redis-compatible store's driver: its port, `reply` or `save`, the service it is a replica
/// of, and why.
type RedisOf = (u16, &'static str, Option<String>, String);

/// A Redis-compatible store's driver, or None.
fn redis_of(s: &Svc) -> Option<RedisOf> {
    let img = image_name(&s.image);
    let kind = REDIS_IMAGES.iter().find(|k| img.contains(*k))?;
    let port = s
        .port
        .or_else(|| opt(&s.cmd, &["--port", "port"]).and_then(|p| p.parse().ok()))
        .unwrap_or(6379);
    let line = s.cmd.join(" ");
    let fsync_always = opt(&s.cmd, &["--appendfsync", "appendfsync"]).as_deref() == Some("always")
        && opt(&s.cmd, &["--appendonly", "appendonly"]).as_deref() == Some("yes");
    let commit_wait = line.contains("--aof-commit-wait");
    let (ack, why) = if fsync_always || commit_wait {
        (
            "reply",
            "its command line syncs every write, so the write's answer is the acknowledgement",
        )
    } else {
        ("save", "its command line does not sync every write, so the answer of SAVE after the write is the acknowledgement")
    };
    let replica = opt(
        &s.cmd,
        &["--replicaof", "replicaof", "--slaveof", "slaveof"],
    )
    .map(|v| v.split([':', ' ']).next().unwrap_or("").to_string())
    .filter(|v| !v.is_empty());
    Some((
        port,
        ack,
        replica,
        format!("{kind} (Redis protocol): {why}"),
    ))
}

/// Repository files worth reading, without vendored and built trees.
fn files_under(top: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(top) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if n.starts_with('.')
            || [
                "node_modules",
                "vendor",
                "target",
                "dist",
                "build",
                "hydo",
                "hydo-out",
                "images",
            ]
            .contains(&n)
        {
            continue;
        }
        if p.is_dir() {
            if depth > 0 {
                files_under(&p, depth - 1, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// The OpenAPI descriptions of a repository.
pub fn openapi_files(top: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    files_under(top, 5, &mut all);
    all.into_iter()
        .filter(|p| {
            let n = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            (n.starts_with("openapi") || n.starts_with("swagger"))
                && (n.ends_with(".json") || n.ends_with(".yaml") || n.ends_with(".yml"))
        })
        .collect()
}

fn resolve<'a>(spec: &'a Value, v: &'a Value) -> &'a Value {
    let mut cur = v;
    for _ in 0..8 {
        match cur.get("$ref").and_then(Value::as_str) {
            Some(r) if r.starts_with("#/") => {
                let mut x = spec;
                for part in r[2..].split('/') {
                    x = x
                        .get(part.replace("~1", "/").replace("~0", "~"))
                        .unwrap_or(&Value::Null);
                }
                cur = x;
            }
            _ => return cur,
        }
    }
    cur
}

/// A JSON body for a schema: string fields hold `{v}` (an id-like field `{id}`), numbers 1,
/// booleans true, enumerations their first value, examples as given.
fn body_for(spec: &Value, schema: &Value, depth: usize) -> Value {
    let s = resolve(spec, schema);
    if let Some(e) = s.get("example") {
        if !e.is_object() {
            return e.clone();
        }
    }
    if let Some(Value::Array(e)) = s.get("enum") {
        if let Some(f) = e.first() {
            return f.clone();
        }
    }
    if let Some(Value::Array(all)) = s.get("allOf") {
        let mut m = Map::new();
        for a in all {
            if let Value::Object(o) = body_for(spec, a, depth) {
                m.extend(o);
            }
        }
        return Value::Object(m);
    }
    for k in ["oneOf", "anyOf"] {
        if let Some(Value::Array(a)) = s.get(k) {
            if let Some(f) = a.first() {
                return body_for(spec, f, depth);
            }
        }
    }
    let ty = s.get("type").and_then(|t| match t {
        Value::String(x) => Some(x.clone()),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .find(|x| *x != "null")
            .map(str::to_string),
        _ => None,
    });
    match ty.as_deref().unwrap_or(if s.get("properties").is_some() {
        "object"
    } else {
        "string"
    }) {
        "object" if depth < 4 => {
            let props = s
                .get("properties")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let req: Vec<String> = s
                .get("required")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let mut m = Map::new();
            for (k, p) in &props {
                let ro = resolve(spec, p)
                    .get("readOnly")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if ro || (!req.is_empty() && !req.contains(k)) {
                    continue;
                }
                let v = if resolve(spec, p).get("type").and_then(Value::as_str) == Some("string")
                    && resolve(spec, p).get("enum").is_none()
                    && resolve(spec, p)
                        .get("format")
                        .and_then(Value::as_str)
                        .is_none()
                {
                    Value::String(if k == "id" || k.ends_with("_id") {
                        "{id}".into()
                    } else {
                        "{v}".into()
                    })
                } else {
                    body_for(spec, p, depth + 1)
                };
                m.insert(k.clone(), v);
            }
            Value::Object(m)
        }
        "object" => Value::Object(Map::new()),
        "array" => Value::Array(Vec::new()),
        "integer" | "number" => Value::from(1),
        "boolean" => Value::Bool(true),
        _ => Value::String("{v}".into()),
    }
}

fn json_body(spec: &Value, op: &Value) -> Option<Value> {
    let rb = resolve(spec, op.get("requestBody")?);
    let content = rb.get("content")?.as_object()?;
    let media = content
        .iter()
        .find(|(k, _)| k.contains("json"))
        .map(|(_, v)| v)?;
    Some(body_for(spec, media.get("schema")?, 0))
}

/// The id field of a create's answer: the 2xx answer's schema's `id`, or any `*id` field.
fn answer_id(spec: &Value, op: &Value) -> Option<String> {
    let rs = op.get("responses")?.as_object()?;
    for (code, r) in rs {
        if !code.starts_with('2') {
            continue;
        }
        let r = resolve(spec, r);
        let Some(content) = r.get("content").and_then(Value::as_object) else {
            continue;
        };
        for m in content.values() {
            let s = resolve(spec, m.get("schema").unwrap_or(&Value::Null));
            if let Some(p) = s.get("properties").and_then(Value::as_object) {
                if p.contains_key("id") {
                    return Some("id".into());
                }
                if let Some(k) = p.keys().find(|k| k.to_ascii_lowercase().ends_with("id")) {
                    return Some(k.clone());
                }
            }
        }
    }
    None
}

/// One HTTP resource read from an OpenAPI description: the lines under `resource ... http`.
pub fn from_openapi(spec: &Value) -> Option<(Vec<String>, String)> {
    let paths = spec.get("paths")?.as_object()?;
    let base = spec
        .get("servers")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.get("url"))
        .and_then(Value::as_str)
        .map(|u| {
            // a URL's path part only: https://api.x/v1 -> /v1
            let p = u
                .split("://")
                .nth(1)
                .map(|r| r.find('/').map(|k| &r[k..]).unwrap_or(""))
                .unwrap_or(u);
            p.trim_end_matches('/').to_string()
        })
        .unwrap_or_default();
    let mut names: Vec<&String> = paths.keys().collect();
    names.sort();
    // a path ending in one parameter, with a GET: the read by id
    let item_of = |p: &str| -> Option<(String, String)> {
        let (col, last) = p.rsplit_once('/')?;
        if last.starts_with('{') && last.ends_with('}') && !col.contains('{') {
            Some((col.to_string(), last.to_string()))
        } else {
            None
        }
    };
    // 1. PUT <col>/{x} with GET: the client names the item
    for p in &names {
        let Some((col, param)) = item_of(p) else {
            continue;
        };
        let ops = &paths[*p];
        if let (Some(put), Some(_)) = (ops.get("put"), ops.get("get")) {
            let body = json_body(spec, put).unwrap_or(Value::Object(Map::new()));
            let lines = vec![
                format!("  write PUT {base}{col}/{{id}} {body}"),
                "  sid client".into(),
                format!("  read {base}{col}/{{id}}"),
            ];
            return Some((
                lines,
                format!("the OpenAPI description's PUT {p} and GET {p} ({param})"),
            ));
        }
    }
    // 2. POST <col> and GET <col>/{x}: the system names the item
    for p in &names {
        let Some((col, _)) = item_of(p) else { continue };
        let (Some(post), Some(_)) = (
            paths.get(&col).and_then(|o| o.get("post")),
            paths[*p].get("get"),
        ) else {
            continue;
        };
        let body = json_body(spec, post).unwrap_or(Value::Object(Map::new()));
        let id = answer_id(spec, post).unwrap_or_else(|| "id".into());
        let lines = vec![
            format!("  write POST {base}{col} {body}"),
            format!("  sid json {id}"),
            format!("  read {base}{col}/{{sid}}"),
        ];
        return Some((
            lines,
            format!("the OpenAPI description's POST {col} and GET {p}"),
        ));
    }
    None
}

/// A resource guessed from the write routes: a POST route of class `data` without a parameter.
fn from_routes(top: &Path) -> Option<(Vec<String>, String)> {
    let w = crate::writescan::scan_writes(top);
    let r = w.routes.iter().find(|r| {
        r.method == "POST" && r.class == "data" && !r.path.contains('{') && r.path.starts_with('/')
    })?;
    let path = r.path.trim_end_matches('/');
    let lines = vec![
        format!(
            "  write POST {path} {{\"name\":\"{{v}}\",\"title\":\"{{v}}\",\"value\":\"{{v}}\"}}"
        ),
        "  sid json id".into(),
        format!("  read {path}/{{sid}}"),
        "  guess".into(),
    ];
    Some((
        lines,
        format!(
            "the write route POST {} ({}:{}), with a guessed body and a read at {path}/{{id}}",
            r.path, r.file, r.line
        ),
    ))
}

/// Infrastructure images that an application talks to, not the application itself: no API of
/// the project.
const INFRA: &[&str] = &[
    "postgres",
    "mysql",
    "mariadb",
    "mongo",
    "rabbitmq",
    "kafka",
    "zookeeper",
    "nginx",
    "traefik",
    "caddy",
    "minio",
    "memcached",
    "etcd",
    "elasticsearch",
    "opensearch",
    "clickhouse",
    "nats",
];

/// The plan and the files for these services.
pub fn generate(manifest_text: &str, top: &Path) -> Result<Generated, String> {
    let svcs = services(manifest_text)?;
    let mut g = Generated::default();
    let mut plan = String::from(
        "# The plan of hydo-drive, written by `hydo onboard --auto` (hydo/onboard/MANIFEST.md,\n\
         # \"A client without code\"). Each resource is a place that hydo-drive writes items to and\n\
         # reads them back from. Edit a line when the trial write of `hydo-drive init` says so.\n",
    );
    let mut res = 0;
    let mut async_http = false;
    let mut replicas_at_all = false;
    let mut ready: Vec<(String, String)> = Vec::new();
    let mut body = String::new();
    // Redis-compatible primaries, with their replicas
    let redis: Vec<(Svc, RedisOf)> = svcs
        .iter()
        .filter_map(|s| redis_of(s).map(|r| (s.clone(), r)))
        .collect();
    for (s, (port, ack, replica_of, why)) in &redis {
        ready.push((
            s.name.clone(),
            format!("hydo-drive ready redis {}:{port}", host_of(s)),
        ));
        if let Some(p) = replica_of {
            g.said.push(format!(
                "{}: a replica of {p}, compared with it after the heal",
                s.name
            ));
            continue;
        }
        let id = format!("r{res}");
        res += 1;
        body.push_str(&format!(
            "resource {id} redis {}:{port}\n  service {}\n  ack {ack}\n",
            host_of(s),
            s.name
        ));
        for (r, (rport, _, rof, _)) in &redis {
            if rof.as_deref() == Some(s.name.as_str()) {
                body.push_str(&format!("  replica {}:{rport}\n", host_of(r)));
                replicas_at_all = true;
            }
        }
        g.said.push(format!("{}: resource {id}, {why}", s.name));
    }
    // known HTTP APIs
    for s in &svcs {
        if image_name(&s.image).contains("meilisearch") {
            let port = s.port.unwrap_or(7700);
            let id = format!("r{res}");
            res += 1;
            async_http = true;
            body.push_str(&format!(
                "resource {id} http {}:{port}\n  service {}\n",
                host_of(s),
                s.name
            ));
            if let Some((_, k)) = s.env.iter().find(|(k, _)| k == "MEILI_MASTER_KEY") {
                body.push_str(&format!("  header Authorization: Bearer {k}\n"));
            }
            body.push_str(
                "  write POST /indexes/hydo/documents?primaryKey=id [{\"id\":\"{id}\",\"v\":\"{v}\"}]\n  sid client\n  read /indexes/hydo/documents/{id}\n",
            );
            ready.push((
                s.name.clone(),
                format!("hydo-drive ready http {}:{port} /health", host_of(s)),
            ));
            g.said.push(format!(
                "{}: resource {id}, Meilisearch's documents API (an addition is acknowledged when it is enqueued; the read-back waits for it)",
                s.name
            ));
        }
    }
    let driven: Vec<String> = g
        .said
        .iter()
        .map(|l| l.split(':').next().unwrap_or("").to_string())
        .collect();
    // the project's own API: the first service with a port that is no store and no known image
    let app = svcs.iter().find(|s| {
        let n = image_name(&s.image);
        !driven.contains(&s.name) && s.port.is_some() && !INFRA.iter().any(|i| n.contains(i))
    });
    if let Some(s) = app {
        let found = openapi_files(top)
            .into_iter()
            .find_map(|p| {
                let t = std::fs::read_to_string(&p).ok()?;
                let spec = hydo_compose::openapi::load_spec(&t).ok()?;
                from_openapi(&spec).map(|(l, w)| {
                    (
                        l,
                        format!("{w}, {}", p.strip_prefix(top).unwrap_or(&p).display()),
                    )
                })
            })
            .or_else(|| from_routes(top));
        if let Some((lines, why)) = found {
            let id = format!("r{res}");
            res += 1;
            let port = s.port.unwrap_or(80);
            body.push_str(&format!(
                "resource {id} http {}:{port}\n  service {}\n",
                host_of(s),
                s.name
            ));
            for l in lines {
                body.push_str(&l);
                body.push('\n');
            }
            ready.push((
                s.name.clone(),
                format!("hydo-drive ready http {}:{port}", host_of(s)),
            ));
            g.said.push(format!("{}: resource {id}, {why}", s.name));
        }
    }
    for s in &svcs {
        if !g
            .said
            .iter()
            .any(|l| l.starts_with(&format!("{}:", s.name)))
        {
            g.said.push(format!(
                "{}: no resource (no known protocol, OpenAPI description or write route for it)",
                s.name
            ));
        }
    }
    if res == 0 {
        g.needs = Some(NEEDS_RESOURCE.to_string());
        let (host, port) = svcs
            .iter()
            .find(|s| s.port.is_some())
            .map(|s| (host_of(s), s.port.unwrap_or(80)))
            .unwrap_or(("127.0.0.1".into(), 80));
        body.push_str(&format!(
            "# No service got a resource. An example for an HTTP API, to edit and uncomment:\n\
             # resource r0 http {host}:{port}\n\
             #   write POST /items {{\"name\":\"{{v}}\"}}\n\
             #   sid json id\n\
             #   read /items/{{sid}}\n"
        ));
    }
    let settle = if async_http { 120 } else { 60 };
    plan.push_str(&format!("settle {settle}\n"));
    plan.push_str(&body);
    g.plan = plan;
    g.files.push((
        "workload/first_drive_init".into(),
        "#!/bin/sh\n# hydo: timeout=150\n# The plan's setup, then one trial write and read per resource: a plan that the system\n# refuses stops the run here with one line that names the line to fix.\nexec hydo-drive init --wait 120\n".into(),
    ));
    g.files.push((
        "workload/parallel_driver_drive_write".into(),
        "#!/bin/sh\n# hydo: timeout=30\n# One write of a new item, recorded in the messages history drive (hydo-drive).\nexec hydo-drive write\n".into(),
    ));
    g.files.push((
        "checks/eventually_drive_serves".into(),
        "#!/bin/sh\n# hydo: within=60 after=heal poll=2\n# hydo-msg: every resource takes a write and shows it after the faults end\nexec hydo-drive serves\n".into(),
    ));
    if replicas_at_all {
        g.files.push((
            "checks/eventually_drive_replicas".into(),
            "#!/bin/sh\n# hydo: within=60 after=heal poll=2\n# hydo-msg: every replica holds what its primary holds after the faults end\nexec hydo-drive replicas\n".into(),
        ));
    }
    g.manifest = rewrite(manifest_text, &ready, settle);
    Ok(g)
}

/// The import's manifest with the TODO placeholders replaced.
pub fn rewrite(text: &str, ready: &[(String, String)], settle: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut top = String::new();
    let mut svc = String::new();
    let mut skip_indent: Option<usize> = None;
    let has = |k: &str| text.lines().any(|l| l.starts_with(&format!("{k}:")));
    let lines: Vec<&str> = text.lines().collect();
    // a service's `# ready: TODO` comment comes before its `- name:` line
    let next_name = |from: usize| -> String {
        lines[from..]
            .iter()
            .find_map(|l| l.trim_start().strip_prefix("- name: "))
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .to_string()
    };
    let mut todo_block = false;
    out.push("# `hydo onboard --auto` replaced the import's placeholders with the workload and the checks of".into());
    out.push("# hydo's ready-made client hydo-drive (hydo/workload/helper_drive.conf; MANIFEST.md, \"A client".into());
    out.push("# without code\").".into());
    for (i, l) in lines.iter().enumerate() {
        let l = *l;
        let ind = l.len() - l.trim_start().len();
        if ind == 0 && l.starts_with("# TODO(") {
            todo_block = true;
            continue;
        }
        if todo_block && ind == 0 && l.starts_with('#') {
            continue;
        }
        todo_block = false;
        if l.trim_start().starts_with("# ready: TODO")
            && ready.iter().any(|(n, _)| *n == next_name(i))
        {
            continue;
        }
        if let Some(si) = skip_indent {
            if l.trim().is_empty() || ind > si {
                continue;
            }
            skip_indent = None;
        }
        if ind == 0 && !l.trim().is_empty() && !l.starts_with('#') {
            top = l.split(':').next().unwrap_or("").to_string();
            if top == "invariants" {
                skip_indent = Some(0);
                continue;
            }
        }
        let t = l.trim_start();
        if top == "description" && ind == 0 && l.contains("TODO") {
            out.push(l.replace("TODO: what is tested", "every acknowledged write of hydo-drive is read back after kills, pauses, network faults, power cuts, clock steps and disk faults"));
            continue;
        }
        if l.starts_with("guest:") && !text.contains("clock_after_cut") {
            out.push(l.to_string());
            out.push(
                "  clock_after_cut: 60   # a real machine's clock runs on across a power cut"
                    .into(),
            );
            continue;
        }
        if top == "services" {
            if let Some(n) = t.strip_prefix("- name: ") {
                svc = n.trim().trim_matches('"').to_string();
            }
            if t.starts_with("ready: ") {
                if let Some((_, r)) = ready.iter().find(|(n, _)| *n == svc) {
                    let pad = " ".repeat(ind);
                    if !(t == "ready: \"true\"" || t.starts_with("ready: \"true\"")) {
                        // the Compose healthcheck may need a tool that the image lacks
                        out.push(format!(
                            "{pad}# the import's check: {}",
                            t.trim_start_matches("ready: ")
                        ));
                    }
                    out.push(format!(
                        "{pad}ready: \"{r}\"   # hydo-drive's probe of its protocol"
                    ));
                    if !text.contains("ready_timeout:") {
                        out.push(format!("{pad}ready_timeout: 120"));
                    }
                    continue;
                }
            }
        }
        if top == "workload" && ind == 2 && t.starts_with("run:") {
            skip_indent = Some(2);
            continue;
        }
        out.push(l.to_string());
    }
    let mut s = out.join("\n");
    s.push('\n');
    if !has("test") {
        s.push_str(&format!(
            "test:   # the commands of workload/ (hydo-drive): two writers a round\n  parallel: 2\n  per_round: 2\n  round_ms: 300\n  command_timeout: {}\n",
            settle + 60
        ));
    }
    if !has("errors") {
        s.push_str("errors: true   # the services' ERROR lines and panics become findings (hydo/known-errors.yaml)\n");
    }
    if !has("checks") {
        s.push_str(
            "checks:\n  - id: writes\n    type: messages\n    history: drive                 # hydo-drive records every write here\n    msg: every write that the system acknowledged is still there\n    final: hydo-drive readback     # the read-back of every acknowledged write\n    claims:\n      acked_outcome:\n        effect: recorded\n",
        );
    }
    s
}

/// Writes the plan and the files into the hydo/ folder, and the new hydo.yaml.
pub fn write(g: &Generated, hydo_dir: &Path) -> Result<(), String> {
    let put = |rel: &str, text: &str, exec: bool| -> Result<(), String> {
        let p = hydo_dir.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        #[cfg(unix)]
        if exec {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
        }
        let _ = exec;
        Ok(())
    };
    put("workload/helper_drive.conf", &g.plan, false)?;
    for (p, t) in &g.files {
        put(p, t, true)?;
    }
    put("hydo.yaml", &g.manifest, false)
}

/// Why `hydo onboard --auto` cannot start, in one line: a hydo/ folder that it did not write, or
/// nothing to import.
pub fn refuse_start(dir: &Path, had_hydo: bool, importable: bool) -> Option<String> {
    let ours = dir.join("hydo/workload/helper_drive.conf").is_file();
    if had_hydo && !ours {
        return Some(format!(
            "--auto starts only a new hydo/ folder, and {} has one that --auto did not write: move it away, or go on by hand (hydo guide workflow)",
            dir.display()
        ));
    }
    if !had_hydo && !importable {
        return Some(
            "--auto needs a Compose file or Kubernetes manifests to import (hydo onboard --compose FILE names one); without them, write hydo/hydo.yaml by hand (hydo init)".into(),
        );
    }
    None
}

/// One step of `--auto`: `hydo <args>` (or `sh <script>`) in `dir`, its output shown as it comes.
fn step(n: usize, of: usize, what: &str, dir: &Path, prog: &str, args: &[String]) -> (bool, f64) {
    let shown: Vec<String> = args
        .iter()
        .map(|a| {
            if a.contains(' ') {
                format!("'{a}'")
            } else {
                a.clone()
            }
        })
        .collect();
    println!(
        "hydo: auto: step {n} of {of}, {what}: {} {}",
        if prog == "sh" { "sh" } else { "hydo" },
        shown.join(" ")
    );
    let t = std::time::Instant::now();
    let exe = if prog == "sh" {
        PathBuf::from("sh")
    } else {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hydo"))
    };
    let ok = std::process::Command::new(exe)
        .args(args)
        .current_dir(dir)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let secs = t.elapsed().as_secs_f64();
    println!("hydo: auto: step {n} of {of} took {secs:.0} s");
    (ok, secs)
}

/// The `hydo-drive: plan:` lines that a run's files hold: what a person must fix in the plan.
fn plan_lines(out: &Path) -> Vec<String> {
    let mut files = Vec::new();
    files_under(out, 3, &mut files);
    let mut v: Vec<String> = Vec::new();
    for f in files {
        if std::fs::metadata(&f)
            .map(|m| m.len() > 64 << 20)
            .unwrap_or(true)
        {
            continue;
        }
        let Ok(b) = std::fs::read(&f) else { continue };
        for l in String::from_utf8_lossy(&b).lines() {
            if let Some(k) = l.find("hydo-drive: plan: ") {
                let t = l[k..].trim().to_string();
                if !v.contains(&t) {
                    v.push(t);
                }
            }
        }
    }
    v
}

fn json_at(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

/// `hydo onboard --auto` after the import: generate, fetch, build, one clean run, explore.
pub fn run_auto(
    dir: &Path,
    had_hydo: bool,
    seeds: &str,
    workers: Option<&str>,
    explore: bool,
) -> i32 {
    let t0 = std::time::Instant::now();
    let hydo = dir.join("hydo");
    let of = if explore { 5 } else { 4 };
    // 1. the client
    if had_hydo {
        println!("hydo: auto: step 1 of {of}, the client: hydo/workload/helper_drive.conf is there, kept as it is");
        let plan =
            std::fs::read_to_string(hydo.join("workload/helper_drive.conf")).unwrap_or_default();
        if !plan_has_resource(&plan) {
            println!("hydo: auto: {NEEDS_RESOURCE}");
            return 1;
        }
    } else {
        println!("hydo: auto: step 1 of {of}, the client: hydo-drive's plan from the import, the images and the repository's API");
        let text = match std::fs::read_to_string(hydo.join("hydo.yaml")) {
            Ok(t) => t,
            Err(e) => {
                println!("hydo: auto: hydo/hydo.yaml: {e}");
                return 1;
            }
        };
        let g = match generate(&text, dir) {
            Ok(g) => g,
            Err(e) => {
                println!("hydo: auto: {e}");
                return 1;
            }
        };
        for l in &g.said {
            println!("hydo: auto:   {l}");
        }
        if let Err(e) = write(&g, &hydo) {
            println!("hydo: auto: {e}");
            return 1;
        }
        println!("hydo: auto:   wrote hydo/workload/helper_drive.conf, {} commands and checks, and hydo/hydo.yaml's workload, test:, checks: and errors:", g.files.len());
        if let Some(line) = &g.needs {
            println!("hydo: auto: {line}");
            return 1;
        }
    }
    // 2. the images
    let fetch = hydo.join("fetch-images.sh");
    if fetch.is_file() {
        let (ok, _) = step(
            2,
            of,
            "the images",
            dir,
            "sh",
            &[fetch.display().to_string()],
        );
        if !ok {
            println!("hydo: auto: fetching the images stopped (above): a person must make them reachable (a registry login, or `hydo compose --from-docker`), then run `hydo onboard --auto` again");
            return 1;
        }
    }
    // 3. the image
    let (ok, _) = step(
        3,
        of,
        "the image",
        dir,
        "hydo",
        &["build".into(), "hydo/hydo.yaml".into()],
    );
    if !ok {
        println!("hydo: auto: the build stopped (above): a person must fix what it names in hydo/hydo.yaml, then run `hydo onboard --auto` again");
        return 1;
    }
    // 4. one run without faults
    let clean = dir.join("hydo-out/auto/clean");
    let _ = std::fs::remove_dir_all(&clean);
    let (_, run_s) = step(
        4,
        of,
        "one run without faults",
        dir,
        "hydo",
        &[
            "run".into(),
            "disk=none | run".into(),
            "--out".into(),
            "hydo-out/auto/clean".into(),
        ],
    );
    let r = json_at(&clean.join("result.json"));
    let kind = r
        .as_ref()
        .and_then(|r| r["verdict"]["kind"].as_str())
        .unwrap_or("none")
        .to_string();
    let text = r
        .as_ref()
        .and_then(|r| r["verdict"]["text"].as_str())
        .unwrap_or("")
        .to_string();
    if kind != "ok" {
        for l in plan_lines(&clean) {
            println!("hydo: auto: {l}");
        }
        println!(
            "hydo: auto: the run without faults did not pass ({}): a person must read `hydo report hydo-out/auto/clean` and fix the plan, the service or a check before an exploration means anything",
            if text.is_empty() { "no verdict".to_string() } else { text }
        );
        return 1;
    }
    let to_clean = t0.elapsed().as_secs_f64();
    println!("hydo: auto: the run without faults passed: {text} ({run_s:.0} s; {to_clean:.0} s from the start of --auto)");
    if !explore {
        return 0;
    }
    // 5. the first exploration (hydo guide workflow, "The first hour of exploring")
    let exp = dir.join("hydo-out/auto/explore");
    let _ = std::fs::remove_dir_all(&exp);
    let mut args: Vec<String> = [
        "explore",
        "--seeds",
        seeds,
        "--strategy",
        "process",
        "--no-shrink",
        "--out",
        "hydo-out/auto/explore",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    let groups = std::fs::read_to_string(hydo.join("hydo.yaml"))
        .map(|t| t.lines().any(|l| l.starts_with("groups:")))
        .unwrap_or(false);
    if groups {
        args.insert(5, "--cluster-faults".into());
    }
    if let Some(w) = workers {
        args.extend(["--workers".to_string(), w.to_string()]);
    }
    step(5, of, "the first exploration", dir, "hydo", &args);
    let e = json_at(&exp.join("exploration.json"));
    let n = e
        .as_ref()
        .and_then(|e| e["summary"]["schedules"].as_u64())
        .unwrap_or(0);
    let f = e
        .as_ref()
        .and_then(|e| e["summary"]["failures"].as_u64())
        .unwrap_or(0);
    println!(
        "hydo: auto: {f} of {n} schedules failed, {:.0} minutes from the start of --auto; `hydo report hydo-out/auto/explore` lists the problems, and each one's command replays it",
        t0.elapsed().as_secs_f64() / 60.0
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMPORTED: &str = "format: 1\nname: df\ndescription: \"imported from docker-compose.yaml (3 services); TODO: what is tested\"\nnetwork: bridge\nguest:\n  ram_mib: 1024\nservices:\n  - name: df1\n    image_ref: \"ghcr.io/dragonflydb/dragonfly:v2.1.0\"\n    cmd: [dragonfly, \"--dir=/data\"]\n    addr: 10.89.0.11\n    ready: \"true\"\n    restart: \"always\"\n  - name: df2\n    image_ref: \"ghcr.io/dragonflydb/dragonfly:v2.1.0\"\n    cmd: [dragonfly, \"--replicaof=df1:6379\"]\n    addr: 10.89.0.12\n    ready: \"true\"\n  - name: db\n    image_ref: \"postgres:16\"\n    port: 5432\n    ready: \"pg_isready\"\nworkload:\n  steps: 20\n  run: |\n    echo TODO\n    exit 1\n  timeout: 300\ninvariants:\n  - id: todo\n    cmd: |\n      exit 2\nfaults: [kill, cut]\n";

    #[test]
    fn a_store_with_a_replica() {
        let g = generate(IMPORTED, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("resource r0 redis 10.89.0.11:6379\n  service df1\n  ack save\n  replica 10.89.0.12:6379\n"), "{}", g.plan);
        assert!(g
            .files
            .iter()
            .any(|(p, _)| p == "checks/eventually_drive_replicas"));
        let m = &g.manifest;
        assert!(
            !m.contains("invariants:") && !m.contains("echo TODO") && !m.contains("TODO"),
            "{m}"
        );
        assert!(m.contains("  steps: 20\n  timeout: 300\n"), "{m}");
        assert!(
            m.contains("    ready: \"hydo-drive ready redis 10.89.0.11:6379\""),
            "{m}"
        );
        assert!(m.contains("    ready: \"pg_isready\""), "{m}");
        assert!(m.contains("faults: [kill, cut]\ntest:"), "{m}");
        assert!(m.contains("final: hydo-drive readback"));
        assert!(m.contains("  clock_after_cut: 60"));
        let v = hydo_manifest::yaml::parse_yaml(m, "m").unwrap();
        assert_eq!(
            v["checks"][0]["claims"]["acked_outcome"]["effect"],
            "recorded"
        );
        assert_eq!(v["test"]["command_timeout"], 120);
        assert!(g.said.iter().any(|l| l.starts_with("db: no resource")));
    }

    #[test]
    fn a_synced_store_acknowledges_with_its_answer() {
        let s = Svc {
            name: "v".into(),
            image: "valkey/valkey:9.1.3-alpine".into(),
            cmd: [
                "valkey-server",
                "--appendonly",
                "yes",
                "--appendfsync",
                "always",
            ]
            .iter()
            .map(|x| x.to_string())
            .collect(),
            ..Default::default()
        };
        assert_eq!(redis_of(&s).unwrap().1, "reply");
        let s = Svc {
            cmd: vec![
                "valkey-server".into(),
                "--replicaof".into(),
                "v1".into(),
                "6379".into(),
            ],
            ..s
        };
        let r = redis_of(&s).unwrap();
        assert_eq!((r.1, r.2.as_deref()), ("save", Some("v1")));
    }

    #[test]
    fn openapi_collections() {
        let spec: Value = serde_json::from_str(r##"{"openapi":"3.0.0","servers":[{"url":"http://x/api"}],
          "paths":{"/notes":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/New"}}}},
                     "responses":{"201":{"content":{"application/json":{"schema":{"properties":{"id":{"type":"integer"}}}}}}}}},
                   "/notes/{noteId}":{"get":{}}},
          "components":{"schemas":{"New":{"type":"object","required":["text","n"],"properties":{"text":{"type":"string"},"n":{"type":"integer"},"x":{"type":"string"}}}}}}"##).unwrap();
        let (l, why) = from_openapi(&spec).unwrap();
        assert_eq!(l[0], "  write POST /api/notes {\"text\":\"{v}\",\"n\":1}");
        assert_eq!(l[1], "  sid json id");
        assert_eq!(l[2], "  read /api/notes/{sid}");
        assert!(why.contains("POST /notes"));
        let spec: Value =
            serde_json::from_str(r#"{"paths":{"/kv/{key}":{"put":{},"get":{}}}}"#).unwrap();
        assert_eq!(from_openapi(&spec).unwrap().0[0], "  write PUT /kv/{id} {}");
    }

    #[test]
    fn nothing_to_drive() {
        let t = "format: 1\nname: x\nservices:\n  - name: db\n    image_ref: postgres:16\n    port: 5432\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        assert!(g
            .needs
            .as_deref()
            .unwrap()
            .contains("no service has an API"));
        assert!(
            !plan_has_resource(&g.plan) && g.plan.contains("# resource r0 http 127.0.0.1:5432")
        );
        assert!(g.manifest.contains("final: hydo-drive readback"));
    }
}
