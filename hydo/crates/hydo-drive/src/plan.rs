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
//!   read /indexes/hydo/documents/{id}               GET; {id}, {sid}; follows a redirect on
//!                                 the same server (Milestone 545); one to another server
//!                                 is judged by its Location (`expect`), a sign-in page is
//!                                 no answer
//!   expect {v}                    the read's answer holds this text (the default);
//!                                 `expect file`: the answer is the uploaded file's bytes
//!   guess                         the generator guessed the write: init says so plainly
//! resource r2 http app:8055       an API behind a sign-in
//!   login POST /token form grant_type=password&username=a   (Milestone 437) a body after
//!                                 `form` is a URL-encoded form, sent as
//!                                 application/x-www-form-urlencoded (any request line)
//!   setup POST /auth/signup {...} a setup line before `login` carries no session
//!   login POST /auth/login {"email":"a@b.c","password":"pw"}
//!   token json data.access_token  the session: `json <path>` or `header <Name>` (sent as
//!                                 `Authorization: Bearer <token>`), `cookie <name>` (sent
//!                                 as a cookie; a login that answers a redirect with it
//!                                 counts, Milestone 445); kept in $HYDO_DRIVE_STATE (/tmp/hydo-drive),
//!                                 signed in again after a 401
//!   setup POST /collections {...} a setup line after `login` carries the session
//!   header Authorization: Basic YWRtaW46cHc=   (Milestone 550, tentative number) a session
//!   login GET /api/v2/token       header takes the place of the plan's header of its name
//!   token json access_token       (a cookie joins the plan's): basic authentication signs
//!                                 in, and the bearer token goes with every other request
//!   firstuser POST /api/setup {...}   (Milestone 493, tentative number) a request that makes
//!                                 the app's first user, sent once by `init` without a session
//!                                 before the `login` line that follows it. Several `login`
//!                                 lines are alternatives, each with the `firstuser` lines
//!                                 before it: `init` takes the first whose sign-in works, and
//!                                 a later sign-in tries that one first
//!   firstuser GET /api/session/properties   (Milestone 496, tentative number) a `keep` after
//!   keep setup_token setup-token  a `firstuser` line keeps a field of its answer for the
//!                                 lines after it (`{setup_token}` in the next `firstuser`
//!                                 body); a `firstuser` line whose kept names all have values
//!                                 is left out, so several reads of one value are alternatives
//!   token json token as x-nd-authorization Bearer   (Milestone 575, tentative number) the
//!                                 field after a scheme word; `csrf`, `{csrf}` and a kept name in
//!                                 a header: src/steps.rs
//!   token auto                    (Milestone 493) the answer's token in a usual field
//!                                 (`token`, `access_token`, `accessToken`, `jwt`, at the top
//!                                 or under `data`) as `Authorization: Bearer`, else the
//!                                 cookies that the answer sets
//!   read POST /api/items/info {"itemId":"{sid}"}   (Milestone 493) a read by another method,
//!                                 with a body: an API whose reads are POSTs
//!                                 `token json <path> as <Header>` (Milestone 434) sends the
//!                                 field as it is in that header; several such lines send
//!                                 several headers (Rocket.Chat: data.userId as X-User-Id and
//!                                 data.authToken as X-Auth-Token)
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
//!   documented cut Kafka does not call fsync by default
//!                                 (Milestone 445: also `kill`, `stop` and `restart` of the
//!                                 resource's service)
//!                                 a loss that the system documents: acknowledged items
//!                                 missing after these faults (`cut`: a power cut of the whole
//!                                 guest; `power-loss`: of the resource's service) are reported
//!                                 as the known finding `drive.<id>.documented_loss`, with the
//!                                 reason, instead of a lost write (needs `guest.faults_file`)
//! ```
//!
//! Milestone 429 (tentative number) added the operations of real findings to an HTTP resource:
//!
//! ```text
//! resource r2 http mm:8065
//!   setup POST /api/v4/teams {"name":"hydo","display_name":"hydo","type":"O"}
//!   keep team id                  the setup's answer's field becomes {team} in later lines
//!   setup POST /api/v4/channels {"team_id":"{team}","name":"hydo","display_name":"h","type":"O"}
//!   keep channel id
//!   write POST /api/v4/posts {"channel_id":"{channel}","message":"{v}"}
//!   list /api/v4/channels/{channel}/posts?per_page=200
//!                                 the collection's list: every acknowledged item shows in it
//!                                 within `settle` at the end (`hydo-drive list` reads it in
//!                                 the workload too, as a client does)
//!   count meta.total_count        the list's count: at least the acknowledged items
//!   patch PUT /api/v4/channels/{channel}/patch {"header":"{v}"}
//!                                 a partial update that `hydo-drive patch` sends while
//!                                 other commands write
//!   aggregate /api/v4/channels/{channel} total_msg_count
//!   children /api/v4/channels/{channel}/posts?per_page=200 order
//!                                 the aggregate moves with the children: at the end, the
//!                                 field minus the children's number is what it was at init
//! resource r3 http n8n:5678
//!   job POST /webhook/hydo-drive {"item":"{id}"}
//!                                 work that the API answers before it is done
//!   jid json executionId          the job's id in the answer
//!   status /rest/executions/{jid} where the job's state is read
//!   done data.status success error crashed canceled
//!                                 the state's field and the values that end a job
//!   ends 240                      every acknowledged job ends within this many seconds
//!                                 after the heal (`hydo-drive jobs`, an eventually_ check)
//! ```
//!
//! Milestone 566 (tentative number) added the retry tester (docs/design/retry-tester.md) to an
//! HTTP resource:
//!
//! ```text
//! resource r0 http pretix:80
//!   write POST /api/v1/organizers/hydo/events/e1/orders/ {"email":"{id}@hydo.test","comment":"{v}"}
//!   idempotency header X-Idempotency-Key
//!                                 each write sends this header with the item's id as its key
//!   retry 60 4                    after the faults, the read-back sends each write that got no
//!                                 answer, a 5xx, a 408, 425 or 429, or a 409 that does not say
//!                                 "already", again with the same key and body for up to 60 s,
//!                                 and every 4th acknowledged write once (0: none); each retry
//!                                 must get a correct answer in that time (the assertion
//!                                 drive.<id>.retry_answers)
//!   dup 409                       answers that say the key's effect is already there (a 409 or
//!                                 another 4xx whose body says "already" or "duplicate" does
//!                                 without this line): the retry is acknowledged
//!   effects /api/v1/organizers/hydo/events/e1/orders/?email={id}%40hydo.test count
//!                                 the read that counts an item's effects: a number at the path,
//!                                 or the length of a list there (else the read finds 0 or 1);
//!                                 the read-back writes the count as f=<count>, which the
//!                                 messages check's `effects: at-most-one` judges
//! ```
//!
//! Milestone 571 (tentative number) added the consistency workload of an HTTP API (`hydo-drive
//! api`, src/api.rs; docs/design/api-consistency.md):
//!
//! ```text
//! resource r0 http app:8080
//!   update PUT /notes/{sid} {"title":"{v}"}   a change of one object: {sid}, {v}, {ver}
//!   delete DELETE /notes/{sid}                its removal (`delete /notes/{sid}` sends DELETE)
//!   field title                               the answer's field that holds the value
//!   version header ETag                       the app claims versions: json <path> | header <Name>
//!   consistency 3 12 3 150                    clients, operations, objects, pause in ms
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
    /// `keep <name> <path>` lines after a setup line: the answer's fields that later lines
    /// name as `{name}`.
    pub keep: Vec<(String, String)>,
    /// `form <body>` (Milestone 437, tentative number): the body is a URL-encoded form, sent
    /// as `application/x-www-form-urlencoded` (Vaultwarden's sign-in, an OAuth token request).
    pub form: bool,
}

impl Req {
    /// The headers of this request: `h`, with the form's `Content-Type` in place of any other.
    pub fn headers(&self, h: &[(String, String)]) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = h.to_vec();
        if self.form {
            out.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
            out.push((
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ));
        }
        out
    }
}

/// A collection's list (`list`, `count`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub path: String,
    pub count: Option<String>,
}

/// An aggregate field and the children it counts (`aggregate`, `children`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    pub path: String,
    pub field: String,
    pub children: Option<(String, String)>,
}

/// Work that the API acknowledges before it is done (`job`, `jid`, `status`, `done`, `ends`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub req: Req,
    pub jid: Option<String>,
    pub status: Option<String>,
    pub field: String,
    pub done: Vec<String>,
    pub ends_s: u64,
}

/// Milestone 566 (tentative number): the retry tester (`retry`, `dup`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retry {
    /// How long the read-back sends a retry again while its answer says "later", in seconds.
    pub window_s: u64,
    /// Every this many acknowledged writes, one is sent once more (0: none).
    pub acked_every: u64,
    /// Answers that say the key's effect is already there (`dup <status>...`).
    pub dup: Vec<u16>,
}

/// Milestone 566 (tentative number): the read that counts an item's effects (`effects /<path>
/// <json path>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effects {
    pub path: String,
    pub field: String,
}

/// A loss that the system documents (`documented <faults> <reason>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documented {
    pub faults: Vec<String>,
    pub reason: String,
}

/// Where a session's token comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Json(String),
    Header(String),
    Cookie(String),
    /// `token json <path> as <Header>` (Milestone 434): the answer's field, sent as it is in the
    /// named header. Several such lines send several headers (Rocket.Chat's `X-User-Id` and
    /// `X-Auth-Token` from the answer of `POST /api/v1/login`).
    JsonAs(String, String),
    /// `token json <path> as <Header> <Scheme>` (Milestone 575, tentative number): the field after
    /// a scheme word in the named header (Navidrome's `x-nd-authorization: Bearer <token>`).
    JsonAsScheme(String, String, String),
    /// `token auto` (Milestone 493, tentative number): a token in a usual field of the answer,
    /// else the cookies that it sets.
    Auto,
}

/// One read of the read chain: its path, and the field of its answer that the next read's
/// `{ref}` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadStep {
    pub path: String,
    pub take: Option<String>,
    /// `GET`, or the method of `read <METHOD> /<path> <body>` (Milestone 493, tentative
    /// number), with its body.
    pub method: String,
    pub body: String,
}

/// Where a `csrf` line's page holds the token (Milestone 575, tentative number).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsrfFrom {
    Json(String),
    Cookie(String),
    Html(String),
}

impl CsrfFrom {
    /// The line's words for it.
    pub fn said(&self) -> String {
        match self {
            CsrfFrom::Json(p) => format!("json {p}"),
            CsrfFrom::Cookie(n) => format!("cookie {n}"),
            CsrfFrom::Html(n) => format!("html {n}"),
        }
    }
}

/// `csrf [<METHOD>] /<path> json <path> | cookie <name> | html <name>` (Milestone 575, tentative
/// number): the page whose answer gives the session's CSRF token, kept as `{csrf}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Csrf {
    pub method: String,
    pub path: String,
    pub from: CsrfFrom,
    /// The line comes after a `login` line: the page is read with the session, after each
    /// sign-in. Before it, the page is read before each sign-in, which sends its token.
    pub after_login: bool,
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
    /// Every `login` line, in order: alternatives (Milestone 493, tentative number). `login`
    /// is the first.
    pub logins: Vec<Req>,
    /// `firstuser` lines, each with the index of the `login` line that follows it.
    pub firstuser: Vec<(usize, Req)>,
    /// The session's `token` lines: one, or several `token json <path> as <Header>`.
    pub tokens: Vec<Token>,
    /// `csrf` lines (Milestone 575, tentative number).
    pub csrf: Vec<Csrf>,
    /// NATS's stream or Kafka's topic, with its replicas.
    pub stream: Option<(String, u32)>,
    pub bucket: Option<String>,
    pub keys: Option<(String, String)>,
    pub region: String,
    pub list: Option<List>,
    pub patch: Option<Req>,
    pub aggregate: Option<Aggregate>,
    pub job: Option<Job>,
    pub documented: Option<Documented>,
    /// `idempotency header <Name>` (Milestone 566, tentative number): each write sends the item's
    /// id as its key in this header.
    pub idem_header: Option<String>,
    pub retry: Option<Retry>,
    pub effects: Option<Effects>,
    /// Milestone 571 (tentative number): the lines of `hydo-drive api`, the consistency
    /// workload of the API (`update`, `delete`, `field`, `version`, `consistency`).
    pub api: Api,
}

/// Where an answer carries an object's version (`version json <path>` or `version header
/// <Name>`): the app claims versions, so each update names the version its client read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Version {
    Json(String),
    Header(String),
}

/// Milestone 571 (tentative number): the consistency workload of an HTTP resource
/// (docs/design/api-consistency.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Api {
    /// `update <METHOD> /<path> <body>`: a change of one object (`{sid}`, `{v}`, `{ver}`).
    pub update: Option<Req>,
    /// `delete [DELETE] /<path>`: the removal of one object.
    pub delete: Option<Req>,
    /// `field <json path>`: the answer's field that holds the object's value; without it, the
    /// value is found in the answer's text.
    pub field: Option<String>,
    pub version: Option<Version>,
    /// `consistency <clients> <operations> [<objects> [<pause ms>]]`.
    pub clients: u32,
    pub ops: u32,
    pub objects: u32,
    pub pause_ms: u64,
}

impl Default for Api {
    fn default() -> Api {
        Api {
            update: None,
            delete: None,
            field: None,
            version: None,
            clients: 3,
            ops: 12,
            objects: 3,
            pause_ms: 150,
        }
    }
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
    let (body, form) = match body.strip_prefix("form ") {
        Some(b) => (b.trim().to_string(), true),
        None => (body, false),
    };
    Ok(Req {
        method,
        path,
        body,
        signed: false,
        keep: Vec::new(),
        form,
    })
}

impl Plan {
    pub fn parse(text: &str) -> Result<Plan, String> {
        let mut p = Plan {
            settle_s: 60,
            resources: Vec::new(),
        };
        // whether a `keep` line belongs to the last `firstuser` line (else the last `setup`)
        let mut keep_firstuser = false;
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let indented = raw.starts_with(' ') || raw.starts_with('\t');
            let l = match raw.find(" #") {
                Some(k)
                    if !raw.trim_start().starts_with("write ")
                        && !raw.trim_start().starts_with("setup ")
                        && !raw.trim_start().starts_with("login ")
                        && !raw.trim_start().starts_with("header ")
                        && !raw.trim_start().starts_with("patch ")
                        && !raw.trim_start().starts_with("job ")
                        && !raw.trim_start().starts_with("firstuser ")
                        && !raw.trim_start().starts_with("read ")
                        && !raw.trim_start().starts_with("update ")
                        && !raw.trim_start().starts_with("delete ")
                        && !raw.trim_start().starts_with("documented ") =>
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
                        keep_firstuser = false;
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
                            logins: Vec::new(),
                            firstuser: Vec::new(),
                            tokens: Vec::new(),
                            csrf: Vec::new(),
                            stream: None,
                            bucket: None,
                            keys: None,
                            region: "us-east-1".into(),
                            list: None,
                            patch: None,
                            aggregate: None,
                            job: None,
                            documented: None,
                            idem_header: None,
                            retry: None,
                            effects: None,
                            api: Api::default(),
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
                    keep_firstuser = false;
                }
                "login" => {
                    let q = req(rest, n)?;
                    if r.login.is_none() {
                        r.login = Some(q.clone());
                    }
                    r.logins.push(q);
                }
                "firstuser" => {
                    let q = req(rest, n)?;
                    r.firstuser.push((r.logins.len(), q));
                    keep_firstuser = true;
                }
                "token" => {
                    let as_header = rest
                        .strip_prefix("json ")
                        .and_then(|f| f.split_once(" as "))
                        .map(|(p, h)| (p.trim(), h.trim()))
                        .filter(|(p, h)| {
                            !p.is_empty()
                                && !h.is_empty()
                                && h.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                        });
                    // Milestone 575 (tentative number): `as <Header> <Scheme>`
                    let with_scheme = rest
                        .strip_prefix("json ")
                        .and_then(|f| f.split_once(" as "))
                        .and_then(|(p, hs)| {
                            let (h, sc) = hs.trim().split_once(' ')?;
                            let (h, sc) = (h.trim(), sc.trim());
                            let word = |w: &str, extra: u8| {
                                !w.is_empty()
                                    && w.bytes().all(|c| c.is_ascii_alphanumeric() || c == extra)
                            };
                            (!p.trim().is_empty() && word(h, b'-') && word(sc, b'_'))
                                .then(|| Token::JsonAsScheme(p.trim().into(), h.into(), sc.into()))
                        });
                    r.tokens.push(match rest.split_once(' ') {
                        _ if with_scheme.is_some() => with_scheme.unwrap_or(Token::Auto),
                        _ if as_header.is_some() => {
                            let (p, h) = as_header.unwrap_or_default();
                            Token::JsonAs(p.into(), h.into())
                        }
                        Some(("json", f)) => Token::Json(f.trim().into()),
                        Some(("header", f)) => Token::Header(f.trim().into()),
                        Some(("cookie", f)) => Token::Cookie(f.trim().into()),
                        _ if rest == "auto" => Token::Auto,
                        _ => {
                            return Err(format!(
                        "line {n}: token json <path> [as <Header> [<Scheme>]] | header <Name> | cookie <name> | auto, not `{rest}`"
                    ))
                        }
                    })
                }
                // Milestone 575 (tentative number): the session's CSRF token
                "csrf" => {
                    let f: Vec<&str> = rest.split_whitespace().collect();
                    let (method, f) = match f.first() {
                        Some(m) if !m.starts_with('/') => (m.to_ascii_uppercase(), &f[1..]),
                        _ => ("GET".to_string(), &f[..]),
                    };
                    let from = match f {
                        [p, "json", x] if p.starts_with('/') => CsrfFrom::Json(x.to_string()),
                        [p, "cookie", x] if p.starts_with('/') => CsrfFrom::Cookie(x.to_string()),
                        [p, "html", x] if p.starts_with('/') => CsrfFrom::Html(x.to_string()),
                        _ => {
                            return Err(format!(
                                "line {n}: csrf [<METHOD>] /<path> json <path> | cookie <name> | html <name>, not `{rest}`"
                            ))
                        }
                    };
                    r.csrf.push(Csrf {
                        method,
                        path: f[0].to_string(),
                        from,
                        after_login: r.login.is_some(),
                    });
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
                "read" => {
                    // `read /path` is a GET; `read POST /path {body}` (Milestone 493,
                    // tentative number) another method with a body
                    let (method, path, body) = match rest.split_once(' ') {
                        Some((m, more))
                            if !m.is_empty()
                                && m.bytes().all(|c| c.is_ascii_uppercase())
                                && more.trim_start().starts_with('/') =>
                        {
                            let q = req(rest, n)?;
                            (q.method, q.path, q.body)
                        }
                        _ => ("GET".to_string(), rest.to_string(), String::new()),
                    };
                    r.reads.push(ReadStep {
                        path,
                        take: None,
                        method,
                        body,
                    })
                }
                "ref" => match r.reads.last_mut() {
                    Some(st) => st.take = Some(rest.into()),
                    None => return Err(format!("line {n}: `ref` follows a `read` line")),
                },
                "expect" => r.expect = rest.into(),
                "guess" => r.guess = true,
                "keep" => {
                    let mut f = rest.split_whitespace();
                    let (Some(name), Some(path), None) = (f.next(), f.next(), f.next()) else {
                        return Err(format!("line {n}: keep <name> <json path>"));
                    };
                    if !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                        || matches!(name, "id" | "v" | "sid" | "ref" | "jid")
                    {
                        return Err(format!(
                            "line {n}: a kept name is letters and digits, and not id, v, sid, ref or jid"
                        ));
                    }
                    // Milestone 496 (tentative number): after a `firstuser` line too (the
                    // setup token that the first user's request takes)
                    let to = if keep_firstuser {
                        r.firstuser.last_mut().map(|(_, q)| q)
                    } else {
                        r.setup.last_mut()
                    };
                    match to {
                        Some(q) => q.keep.push((name.into(), path.into())),
                        None => {
                            return Err(format!(
                                "line {n}: `keep` follows a `setup` or a `firstuser` line"
                            ))
                        }
                    }
                }
                "list" => {
                    r.list = Some(List {
                        path: rest.into(),
                        count: None,
                    })
                }
                "count" => match r.list.as_mut() {
                    Some(li) => li.count = Some(rest.into()),
                    None => return Err(format!("line {n}: `count` follows a `list` line")),
                },
                "patch" => r.patch = Some(req(rest, n)?),
                "aggregate" => match rest.rsplit_once(' ') {
                    Some((p, f)) if p.starts_with('/') => {
                        r.aggregate = Some(Aggregate {
                            path: p.trim().into(),
                            field: f.into(),
                            children: None,
                        })
                    }
                    _ => return Err(format!("line {n}: aggregate /<path> <json path>")),
                },
                "children" => match (rest.rsplit_once(' '), r.aggregate.as_mut()) {
                    (Some((p, f)), Some(a)) if p.starts_with('/') => {
                        a.children = Some((p.trim().into(), f.into()))
                    }
                    (_, None) => {
                        return Err(format!("line {n}: `children` follows an `aggregate` line"))
                    }
                    _ => return Err(format!("line {n}: children /<path> <json path of a list>")),
                },
                "job" => {
                    r.job = Some(Job {
                        req: req(rest, n)?,
                        jid: None,
                        status: None,
                        field: String::new(),
                        done: Vec::new(),
                        ends_s: 300,
                    })
                }
                "jid" | "status" | "done" | "ends" => {
                    let Some(j) = r.job.as_mut() else {
                        return Err(format!("line {n}: `{key}` follows a `job` line"));
                    };
                    match key {
                        "jid" => match rest.split_once(' ') {
                            Some(("json", f)) => j.jid = Some(f.trim().into()),
                            _ => return Err(format!("line {n}: jid json <path>")),
                        },
                        "status" => j.status = Some(rest.into()),
                        "done" => {
                            let mut f = rest.split_whitespace();
                            j.field = f.next().unwrap_or("").into();
                            j.done = f.map(str::to_string).collect();
                            if j.done.is_empty() {
                                return Err(format!(
                                    "line {n}: done <json path> <value that ends a job> ..."
                                ));
                            }
                        }
                        _ => {
                            j.ends_s = rest
                                .parse()
                                .map_err(|_| format!("line {n}: ends takes seconds"))?
                        }
                    }
                }
                // Milestone 566 (tentative number): the retry tester
                "idempotency" => match rest.split_once(' ') {
                    Some(("header", h))
                        if !h.trim().is_empty()
                            && h.trim()
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') =>
                    {
                        r.idem_header = Some(h.trim().into())
                    }
                    _ => return Err(format!("line {n}: idempotency header <Name>, not `{rest}`")),
                },
                "retry" => {
                    let f: Vec<&str> = rest.split_whitespace().collect();
                    let num = |k: usize| f.get(k).map(|v| v.parse::<u64>());
                    let (window_s, acked_every) = match (num(0), num(1), f.len()) {
                        (Some(Ok(w)), None, 1) if w > 0 => (w, 0),
                        (Some(Ok(w)), Some(Ok(a)), 2) if w > 0 => (w, a),
                        _ => {
                            return Err(format!(
                                "line {n}: retry <seconds> [<every Nth acknowledged write>], not `{rest}`"
                            ))
                        }
                    };
                    let dup = r.retry.take().map(|x| x.dup).unwrap_or_default();
                    r.retry = Some(Retry {
                        window_s,
                        acked_every,
                        dup,
                    });
                }
                "dup" => {
                    let codes: Result<Vec<u16>, _> =
                        rest.split_whitespace().map(str::parse::<u16>).collect();
                    match (codes, r.retry.as_mut()) {
                        (Ok(c), Some(x))
                            if !c.is_empty() && c.iter().all(|k| (400..500).contains(k)) =>
                        {
                            x.dup = c
                        }
                        (_, None) => return Err(format!("line {n}: `dup` follows a `retry` line")),
                        _ => return Err(format!("line {n}: dup <4xx status> ..., not `{rest}`")),
                    }
                }
                "effects" => match rest.rsplit_once(' ') {
                    Some((p, f)) if p.trim().starts_with('/') && !f.is_empty() => {
                        r.effects = Some(Effects {
                            path: p.trim().into(),
                            field: f.into(),
                        })
                    }
                    _ => return Err(format!("line {n}: effects /<path> <json path>")),
                },
                // Milestone 571 (tentative number): the consistency workload's lines
                "update" => r.api.update = Some(req(rest, n)?),
                "delete" => {
                    let rest = if rest.starts_with('/') {
                        format!("DELETE {rest}")
                    } else {
                        rest.to_string()
                    };
                    r.api.delete = Some(req(&rest, n)?)
                }
                "field" => r.api.field = Some(rest.into()),
                "version" => {
                    r.api.version = Some(match rest.split_once(' ') {
                        Some(("json", f)) => Version::Json(f.trim().into()),
                        Some(("header", h)) => Version::Header(h.trim().into()),
                        _ => {
                            return Err(format!(
                                "line {n}: version json <path> | header <Name>, not `{rest}`"
                            ))
                        }
                    })
                }
                "consistency" => {
                    let f: Vec<u64> = rest
                        .split_whitespace()
                        .map(|w| w.parse::<u64>())
                        .collect::<Result<_, _>>()
                        .map_err(|_| {
                            format!("line {n}: consistency <clients> <operations> [<objects> [<pause ms>]]")
                        })?;
                    if f.len() < 2 || f.len() > 4 || f[0] == 0 || f[0] > 16 || f[1] > 1000 {
                        return Err(format!(
                            "line {n}: consistency <clients 1-16> <operations> [<objects> [<pause ms>]]"
                        ));
                    }
                    r.api.clients = f[0] as u32;
                    r.api.ops = f[1] as u32;
                    if let Some(o) = f.get(2) {
                        r.api.objects = (*o).clamp(1, 50) as u32;
                    }
                    if let Some(ms) = f.get(3) {
                        r.api.pause_ms = *ms;
                    }
                }
                "documented" => {
                    let (f, why) = rest.split_once(' ').unwrap_or((rest, ""));
                    let faults: Vec<String> = f.split(',').map(str::to_string).collect();
                    // Milestone 445 (tentative number): also the faults that restart the
                    // resource's service (`kill`, `stop`, `restart`), for a store that the
                    // documentation says keeps its data in memory (ntfy without its cache file)
                    if why.trim().is_empty()
                        || faults.iter().any(|k| {
                            !matches!(
                                k.as_str(),
                                "cut" | "power-loss" | "kill" | "stop" | "restart"
                            )
                        })
                    {
                        return Err(format!(
                            "line {n}: documented cut|power-loss|kill|stop|restart[,...] <the documentation's reason>"
                        ));
                    }
                    r.documented = Some(Documented {
                        faults,
                        reason: why.trim().into(),
                    });
                }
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
            if r.login.is_some() == r.tokens.is_empty() {
                return Err(format!(
                    "resource {}: `login` and `token` come together",
                    r.id
                ));
            }
            if let Some((_, q)) = r.firstuser.iter().find(|(k, _)| *k >= r.logins.len()) {
                return Err(format!(
                    "resource {}: `firstuser {} {}` needs a `login` line after it",
                    r.id, q.method, q.path
                ));
            }
            if r.tokens.len() > 1
                && r.tokens
                    .iter()
                    .any(|t| !matches!(t, Token::JsonAs(..) | Token::JsonAsScheme(..)))
            {
                return Err(format!(
                    "resource {}: several `token` lines are each `token json <path> as <Header>`",
                    r.id
                ));
            }
            if !r.csrf.is_empty() && (r.kind != Kind::Http || r.login.is_none()) {
                return Err(format!(
                    "resource {}: a `csrf` line belongs to an HTTP resource with a `login` line",
                    r.id
                ));
            }
            if r.aggregate.as_ref().is_some_and(|a| a.children.is_none()) {
                return Err(format!(
                    "resource {}: an `aggregate` needs its `children` line",
                    r.id
                ));
            }
            if let Some(j) = &r.job {
                if j.jid.is_none() || j.status.is_none() || j.done.is_empty() {
                    return Err(format!(
                        "resource {}: a `job` needs its `jid`, `status` and `done` lines",
                        r.id
                    ));
                }
            }
            if r.kind != Kind::Http
                && (r.list.is_some()
                    || r.patch.is_some()
                    || r.aggregate.is_some()
                    || r.job.is_some()
                    || r.api != Api::default())
            {
                return Err(format!(
                    "resource {}: `list`, `patch`, `aggregate`, `job`, `update`, `delete`, `field`, `version` and `consistency` are lines of an HTTP resource",
                    r.id
                ));
            }
            if r.kind != Kind::Http
                && (r.retry.is_some() || r.idem_header.is_some() || r.effects.is_some())
            {
                return Err(format!(
                    "resource {}: `idempotency`, `retry` and `effects` are lines of an HTTP resource",
                    r.id
                ));
            }
            if r.retry.is_none() && (r.idem_header.is_some() || r.effects.is_some()) {
                return Err(format!(
                    "resource {}: `idempotency` and `effects` belong to the retry tester: add a `retry` line",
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

/// A template with the kept names put in (`{team}`), after [`fill`]: each `{name}` of `vars`.
pub fn fill_vars(t: &str, vars: &std::collections::BTreeMap<String, String>) -> String {
    let mut o = t.to_string();
    for (k, v) in vars {
        o = o.replace(&format!("{{{k}}}"), v);
    }
    o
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
