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
//!   expect {v}                    the read's answer holds this text (the default);
//!                                 `expect file`: the answer is the uploaded file's bytes
//!   guess                         the generator guessed the write: init says so plainly
//! resource r2 http app:8055       an API behind a sign-in
//!   setup POST /auth/signup {...} a setup line before `login` carries no session
//!   login POST /auth/login {"email":"a@b.c","password":"pw"}
//!   token json data.access_token  the session: `json <path>` or `header <Name>` (sent as
//!                                 `Authorization: Bearer <token>`), `cookie <name>` (sent
//!                                 as a cookie); kept in $HYDO_DRIVE_STATE (/tmp/hydo-drive),
//!                                 signed in again after a 401
//!   setup POST /collections {...} a setup line after `login` carries the session
//!   write POST /files multipart title={v} file=@{id}.png
//!                                 a multipart form: `name=value` fields and `name=@file`
//!                                 files whose bytes come from the item's id (src/bits.rs)
//!   sid json data.id              a dotted path follows the names in order
//!   read /files?title={v}         reads run in order; `ref <path>` takes the previous
//!   ref results.0.id              read's field for `{ref}` in the next
//!   read /files/{ref}/download
//!   expect file
//! resource r3 nats nats:4222      NATS JetStream: one stream, a subject per item
//!   stream hydo 1                 the stream's name and replicas (init creates it)
//! resource r4 s3 minio:9000       an S3-compatible store (signature version 4)
//!   bucket hydo                   init creates it
//!   keys minioadmin minioadmin    the access key and the secret key
//!   region us-east-1
//! resource r5 kafka kafka:9092    Kafka: produce with acks=all, one record per item
//!   topic hydo 1                  the topic's name and replication factor (init creates
//!                                 it with one partition)
//! ```
//!
//! An indented line belongs to the resource above it. `{id}` is the item's id (`r1-17`), `{v}`
//! its value (`hydo-r1-17`), both derived from the resource and the command's entry number, so
//! the read-back recomputes them from the id alone.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Redis,
    Http,
    Nats,
    S3,
    Kafka,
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
    /// A setup request after the plan's `login` line: it carries the session.
    pub signed: bool,
}

/// Where a session's token comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Json(String),
    Header(String),
    Cookie(String),
}

/// One read of the read chain: its path, and the field of its answer that the next read's
/// `{ref}` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadStep {
    pub path: String,
    pub take: Option<String>,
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
    pub reads: Vec<ReadStep>,
    pub expect: String,
    pub guess: bool,
    pub login: Option<Req>,
    pub token: Option<Token>,
    /// NATS's stream or Kafka's topic, with its replicas.
    pub stream: Option<(String, u32)>,
    pub bucket: Option<String>,
    pub keys: Option<(String, String)>,
    pub region: String,
}

impl Resource {
    /// The first read's path.
    pub fn read(&self) -> Option<&str> {
        self.reads.first().map(|r| r.path.as_str())
    }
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
    Ok(Req {
        method,
        path,
        body,
        signed: false,
    })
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
                        && !raw.trim_start().starts_with("login ")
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
                                "line {n}: `resource <id> redis|http|nats|s3|kafka <host:port>`, not `{l}`"
                            ));
                        }
                        let kind = match f[1] {
                            "redis" => Kind::Redis,
                            "http" => Kind::Http,
                            "nats" => Kind::Nats,
                            "s3" => Kind::S3,
                            "kafka" => Kind::Kafka,
                            k => {
                                return Err(format!(
                                    "line {n}: no driver `{k}` (redis, http, nats, s3, kafka)"
                                ))
                            }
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
                            reads: Vec::new(),
                            expect: "{v}".into(),
                            guess: false,
                            login: None,
                            token: None,
                            stream: None,
                            bucket: None,
                            keys: None,
                            region: "us-east-1".into(),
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
                "setup" => {
                    let mut q = req(rest, n)?;
                    q.signed = r.login.is_some();
                    r.setup.push(q);
                }
                "login" => r.login = Some(req(rest, n)?),
                "token" => {
                    r.token = Some(match rest.split_once(' ') {
                        Some(("json", f)) => Token::Json(f.trim().into()),
                        Some(("header", f)) => Token::Header(f.trim().into()),
                        Some(("cookie", f)) => Token::Cookie(f.trim().into()),
                        _ => {
                            return Err(format!(
                        "line {n}: token json <path> | header <Name> | cookie <name>, not `{rest}`"
                    ))
                        }
                    })
                }
                "stream" | "topic" => {
                    let mut f = rest.split_whitespace();
                    let name = f.next().unwrap_or("").to_string();
                    let copies = match f.next() {
                        Some(c) => c
                            .parse()
                            .map_err(|_| format!("line {n}: {key} <name> [replicas]"))?,
                        None => 1,
                    };
                    if name.is_empty() {
                        return Err(format!("line {n}: {key} <name> [replicas]"));
                    }
                    r.stream = Some((name, copies));
                }
                "bucket" => r.bucket = Some(rest.into()),
                "keys" => match rest.split_once(' ') {
                    Some((a, b)) => r.keys = Some((a.trim().into(), b.trim().into())),
                    None => return Err(format!("line {n}: keys <access key> <secret key>")),
                },
                "region" => r.region = rest.into(),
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
                "read" => r.reads.push(ReadStep {
                    path: rest.into(),
                    take: None,
                }),
                "ref" => match r.reads.last_mut() {
                    Some(st) => st.take = Some(rest.into()),
                    None => return Err(format!("line {n}: `ref` follows a `read` line")),
                },
                "expect" => r.expect = rest.into(),
                "guess" => r.guess = true,
                _ => return Err(format!("line {n}: unknown line `{l}`")),
            }
        }
        for r in &p.resources {
            if r.kind == Kind::Http && (r.write.is_none() || r.reads.is_empty()) {
                return Err(format!(
                    "resource {}: an HTTP resource needs a `write` and a `read` line",
                    r.id
                ));
            }
            if r.login.is_some() != r.token.is_some() {
                return Err(format!(
                    "resource {}: `login` and `token` come together",
                    r.id
                ));
            }
            if r.kind == Kind::S3 && r.keys.is_none() {
                return Err(format!(
                    "resource {}: an S3 resource needs its `keys` line",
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

/// A multipart body's parts: (name, value, file name). A `name=@file` part is a file whose
/// bytes come from the item; `None` when the body is not `multipart ...`.
pub fn multipart_parts(body: &str) -> Option<Vec<(String, String, bool)>> {
    let rest = body.strip_prefix("multipart ")?;
    Some(
        rest.split_whitespace()
            .filter_map(|f| f.split_once('='))
            .map(|(k, v)| match v.strip_prefix('@') {
                Some(file) => (k.to_string(), file.to_string(), true),
                None => (k.to_string(), v.to_string(), false),
            })
            .collect(),
    )
}
