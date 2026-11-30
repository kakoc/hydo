//! The plan: `/hydo/workload/helper_drive.conf` (`$HYDO_DRIVE_CONF` overrides), written by
//! `hydo onboard --auto` (hydo's `autogen` module) and edited by hand when a guess was wrong.
//!
//! ```text
//! # comments and empty lines are left out
//! settle 60                       the read-back's wait for a missing item, in seconds
//! resource r0 redis df1:6379      a Redis-compatible store
//!   service df1                   the service that serves it (`hydo-drive ready df1`)
//!   ack save                      reply: the write's answer is the acknowledgement;
//!                                 save: the answer of SAVE after the write is
//!   replica df2:6379              a replica that must hold what the primary holds
//! resource r1 http meili:7700     an HTTP API
//!   service meilisearch
//!   header Content-Type: application/json
//!   setup PUT /indexes/hydo {"primaryKey":"id"}     run once by `hydo-drive init`
//!   write POST /indexes/hydo/documents [{"id":"{id}","v":"{v}"}]
//!   sid client                    client: {id} names the item; json <field>: the answer's
//!                                 field does; location: the Location header's last part
//!   read /indexes/hydo/documents/{id}               GET; {id}, {sid}
//!   expect {v}                    the read's answer holds this text (the default)
//!   guess                         the generator guessed the write: init says so plainly
//! ```
//!
//! An indented line belongs to the resource above it. `{id}` is the item's id (`r1-17`), `{v}`
//! its value (`hydo-r1-17`), both derived from the resource and the command's entry number, so
//! the read-back recomputes them from the id alone.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Redis,
    Http,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ack {
    Reply,
    Save,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sid {
    Client,
    Json(String),
    Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct Resource {
    pub id: String,
    pub kind: Kind,
    pub addr: String,
    pub service: Option<String>,
    pub ack: Ack,
    pub replicas: Vec<String>,
    pub headers: Vec<(String, String)>,
    pub setup: Vec<Req>,
    pub write: Option<Req>,
    pub sid: Sid,
    pub read: Option<String>,
    pub expect: String,
    pub guess: bool,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub settle_s: u64,
    pub resources: Vec<Resource>,
}

fn req(rest: &str, line: usize) -> Result<Req, String> {
    let mut it = rest.splitn(3, ' ');
    let method = it.next().unwrap_or("").trim().to_ascii_uppercase();
    let path = it.next().unwrap_or("").trim().to_string();
    let body = it.next().unwrap_or("").trim().to_string();
    if method.is_empty() || !path.starts_with('/') {
        return Err(format!(
            "line {line}: a request is `<METHOD> /<path> [<body>]`, not `{rest}`"
        ));
    }
    Ok(Req { method, path, body })
}

impl Plan {
    pub fn parse(text: &str) -> Result<Plan, String> {
        let mut p = Plan {
            settle_s: 60,
            resources: Vec::new(),
        };
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let indented = raw.starts_with(' ') || raw.starts_with('\t');
            let l = match raw.find(" #") {
                Some(k)
                    if !raw.trim_start().starts_with("write ")
                        && !raw.trim_start().starts_with("setup ")
                        && !raw.trim_start().starts_with("header ") =>
                {
                    &raw[..k]
                }
                _ => raw,
            };
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let (key, rest) = match l.split_once(' ') {
                Some((k, r)) => (k, r.trim()),
                None => (l, ""),
            };
            if !indented {
                match key {
                    "settle" => {
                        p.settle_s = rest
                            .parse()
                            .map_err(|_| format!("line {n}: settle takes seconds, not `{rest}`"))?
                    }
                    "resource" => {
                        let f: Vec<&str> = rest.split_whitespace().collect();
                        if f.len() != 3 {
                            return Err(format!(
                                "line {n}: `resource <id> redis|http <host:port>`, not `{l}`"
                            ));
                        }
                        let kind = match f[1] {
                            "redis" => Kind::Redis,
                            "http" => Kind::Http,
                            k => return Err(format!("line {n}: no driver `{k}` (redis, http)")),
                        };
                        if !f[0].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                            return Err(format!("line {n}: a resource id is letters and digits"));
                        }
                        p.resources.push(Resource {
                            id: f[0].into(),
                            kind,
                            addr: f[2].into(),
                            service: None,
                            ack: Ack::Reply,
                            replicas: Vec::new(),
                            headers: Vec::new(),
                            setup: Vec::new(),
                            write: None,
                            sid: Sid::Client,
                            read: None,
                            expect: "{v}".into(),
                            guess: false,
                        });
                    }
                    _ => return Err(format!("line {n}: unknown line `{l}`")),
                }
                continue;
            }
            let r = p
                .resources
                .last_mut()
                .ok_or(format!("line {n}: an indented line before any resource"))?;
            match key {
                "service" => r.service = Some(rest.into()),
                "ack" => {
                    r.ack = match rest {
                        "reply" => Ack::Reply,
                        "save" => Ack::Save,
                        _ => return Err(format!("line {n}: ack reply|save, not `{rest}`")),
                    }
                }
                "replica" => r.replicas.push(rest.into()),
                "header" => match rest.split_once(':') {
                    Some((h, v)) => r.headers.push((h.trim().into(), v.trim().into())),
                    None => return Err(format!("line {n}: header <Name>: <value>")),
                },
                "setup" => r.setup.push(req(rest, n)?),
                "write" => r.write = Some(req(rest, n)?),
                "sid" => {
                    r.sid = match rest.split_once(' ') {
                        Some(("json", f)) => Sid::Json(f.trim().into()),
                        _ if rest == "client" => Sid::Client,
                        _ if rest == "location" => Sid::Location,
                        _ => {
                            return Err(format!(
                                "line {n}: sid client | json <field> | location, not `{rest}`"
                            ))
                        }
                    }
                }
                "read" => r.read = Some(rest.into()),
                "expect" => r.expect = rest.into(),
                "guess" => r.guess = true,
                _ => return Err(format!("line {n}: unknown line `{l}`")),
            }
        }
        for r in &p.resources {
            if r.kind == Kind::Http && (r.write.is_none() || r.read.is_none()) {
                return Err(format!(
                    "resource {}: an HTTP resource needs a `write` and a `read` line",
                    r.id
                ));
            }
        }
        if p.resources.is_empty() {
            return Err("the plan names no resource".into());
        }
        Ok(p)
    }

    pub fn find(&self, id: &str) -> Option<&Resource> {
        self.resources.iter().find(|r| r.id == id)
    }
}

/// The item id of a command's write to a resource: `<resource>-<entry>`.
pub fn item_id(rid: &str, entry: &str) -> String {
    format!("{rid}-{entry}")
}

/// The resource of an item id.
pub fn resource_of(item: &str) -> &str {
    item.split_once('-').map(|x| x.0).unwrap_or(item)
}

/// The value an item writes.
pub fn value_of(item: &str) -> String {
    format!("hydo-{item}")
}

/// A template with `{id}`, `{v}` and `{sid}` put in.
pub fn fill(t: &str, id: &str, sid: &str) -> String {
    t.replace("{id}", id)
        .replace("{v}", &value_of(id))
        .replace("{sid}", sid)
}
