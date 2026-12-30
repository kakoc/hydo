//! The project format as types (M114): one document model for `hydo.yaml`, a JSON plan, a plan's
//! `test:` section and the `hydo/` folder. The JSON Schema in `hydo/schema/project-v1.json` is
//! generated from these types (`schema()`), and the permanent example documents in
//! `hydo/schema/examples/project/v1/` are read into them (`read_project`); the tests
//! `tests/format.rs` keep both fixed. The validator (`validate.rs`, `composer.rs`) stays the
//! authority for value rules (names, ranges, references between keys), which are checked after
//! `params:` are replaced; these types fix the keys, their nesting and their kinds of value.
//!
//! Rules of the format (MANIFEST.md "The project format"): a document says `format: 1` (a
//! document without `format:` is read as format 1); within a format version keys are only ever
//! added, never renamed, removed or given another meaning; unknown keys are errors; a breaking
//! change is a new format version, read beside the old one, and `hydo migrate` rewrites old files.
//!
//! Every string value may carry a `{{param}}` reference (`params:`), so a field with a fixed set
//! of values also takes a string that contains one ([`Param`]).

// The doc comments below are also the descriptions of the generated JSON Schema, written in
// the format's own notation (`<name>`, `sha256:<digest>`); rustdoc would read that notation
// as HTML tags, and quoting it would change the schema.
#![allow(rustdoc::invalid_html_tags)]

use indexmap::IndexMap;
use schemars::{json_schema, JsonSchema, Schema, SchemaGenerator};
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::borrow::Cow;

use crate::py::{repr, truthy};
use crate::ManifestError;

/// The project format this hydo reads and writes.
pub const FORMAT: u64 = 1;

/// Every project format there is, with the first hydo release that reads it.
pub const FORMATS: &[(u64, &str)] = &[(1, "0.1.0")];

/// The committed schema of [`FORMAT`], relative to the repository root.
pub const SCHEMA_PATH: &str = "hydo/schema/project-v1.json";

fn err(msg: impl Into<String>) -> ManifestError {
    ManifestError {
        message: msg.into(),
    }
}

// ------------------------------------------------------------------ leaf values

/// A field with a fixed set of values.
pub trait Choice: DeserializeOwned + Serialize + JsonSchema + Copy {
    const NAMES: &'static [&'static str];
}

macro_rules! choice {
    ($(#[$m:meta])* $name:ident { $($var:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub enum $name {
            $(#[serde(rename = $s)] $var),+
        }
        impl Choice for $name {
            const NAMES: &'static [&'static str] = &[$($s),+];
        }
    };
}

const PARAM_PATTERN: &str = r"\{\{[A-Za-z_][A-Za-z0-9_]*\}\}";

fn has_param_ref(s: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(PARAM_PATTERN).unwrap())
        .is_match(s)
}

/// One of a field's values, or a string with a `{{param}}` reference that `params:` (or `hydo
/// build --set`) replaces before the value is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Param<T> {
    Value(T),
    Ref(String),
}

impl<T: Choice> Param<T> {
    pub fn value(&self) -> Option<T> {
        match self {
            Param::Value(v) => Some(*v),
            Param::Ref(_) => None,
        }
    }
}

impl<'de, T: Choice> Deserialize<'de> for Param<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if let Value::String(s) = &v {
            if has_param_ref(s) {
                return Ok(Param::Ref(s.clone()));
            }
        }
        T::deserialize(v.clone()).map(Param::Value).map_err(|_| {
            D::Error::custom(format!(
                "one of {} (or a {{{{param}}}} reference), not {}",
                T::NAMES.join(", "),
                repr(&v)
            ))
        })
    }
}

impl<T: Choice> Serialize for Param<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Param::Value(v) => v.serialize(s),
            Param::Ref(r) => r.serialize(s),
        }
    }
}

impl<T: Choice> JsonSchema for Param<T> {
    fn schema_name() -> Cow<'static, str> {
        format!("{}OrParam", T::schema_name()).into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(g: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "anyOf": [
                g.subschema_for::<T>(),
                g.subschema_for::<ParamRef>(),
            ]
        })
    }
}

/// A string with a `{{param}}` reference (only in the schema: [`Param`] keeps it as a string).
pub struct ParamRef;

impl JsonSchema for ParamRef {
    fn schema_name() -> Cow<'static, str> {
        "ParamRef".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A string with a {{param}} reference, replaced by params: before the value is checked.",
            "type": "string",
            "pattern": PARAM_PATTERN,
        })
    }
}

/// A string, or a whole number (the YAML subset reads bare digits as a number; a command or a
/// name gets its digits).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Str(String),
    Int(serde_json::Number),
}

impl Default for Text {
    fn default() -> Self {
        Text::Str(String::new())
    }
}

impl Text {
    pub fn as_string(&self) -> String {
        match self {
            Text::Str(s) => s.clone(),
            Text::Int(n) => n.to_string(),
        }
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(s) => Ok(Text::Str(s)),
            Value::Number(n) if n.is_i64() || n.is_u64() => Ok(Text::Int(n)),
            other => Err(D::Error::custom(format!(
                "a string (or a whole number), not {}",
                repr(&other)
            ))),
        }
    }
}

impl Serialize for Text {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Text::Str(x) => x.serialize(s),
            Text::Int(n) => n.serialize(s),
        }
    }
}

impl JsonSchema for Text {
    fn schema_name() -> Cow<'static, str> {
        "Text".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A string, or a whole number (written as its digits).",
            "type": ["string", "integer"],
        })
    }
}

/// A string, a number or true/false (free text and environment values).
#[derive(Clone, Debug, PartialEq)]
pub struct Scalar(pub Value);

impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            v @ (Value::String(_) | Value::Number(_) | Value::Bool(_)) => Ok(Scalar(v)),
            other => Err(D::Error::custom(format!(
                "a string, a number or true/false, not {}",
                repr(&other)
            ))),
        }
    }
}

impl Serialize for Scalar {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl JsonSchema for Scalar {
    fn schema_name() -> Cow<'static, str> {
        "Scalar".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A string, a number or true/false.",
            "type": ["string", "number", "boolean"],
        })
    }
}

/// A service's restart policy: a string (Docker Compose's `restart:` words, checked by the
/// validator after `params:` are replaced: `crate::restart`), or false (a bare YAML `no`).
#[derive(Clone, Debug, PartialEq)]
pub struct RestartPolicy(pub Value);

impl<'de> Deserialize<'de> for RestartPolicy {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            v @ (Value::String(_) | Value::Bool(false)) => Ok(RestartPolicy(v)),
            other => Err(D::Error::custom(format!(
                "no, always, on-failure, on-failure:<max> or unless-stopped (a string), not {}",
                repr(&other)
            ))),
        }
    }
}

impl Serialize for RestartPolicy {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl JsonSchema for RestartPolicy {
    fn schema_name() -> Cow<'static, str> {
        "RestartPolicy".into()
    }
    fn json_schema(g: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Docker Compose's restart: words: no (the default), always, unless-stopped, on-failure or on-failure:<max> (0 = no limit); false (a bare YAML no) means no.",
            "anyOf": [
                {"type": "string", "pattern": "^(no|always|unless-stopped|on-failure(:[0-9]+)?)$"},
                {"const": false},
                g.subschema_for::<ParamRef>(),
            ]
        })
    }
}

/// A version pin: "0.1", "0.1.0" or ">=0.1" (a bare 0.1 also reads as that version).
#[derive(Clone, Debug, PartialEq)]
pub struct VersionPin(pub Value);

impl<'de> Deserialize<'de> for VersionPin {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            v @ (Value::String(_) | Value::Number(_)) => Ok(VersionPin(v)),
            other => Err(D::Error::custom(format!(
                "a version such as \"0.1\", \"0.1.0\" or \">=0.1\", not {}",
                repr(&other)
            ))),
        }
    }
}

impl Serialize for VersionPin {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl JsonSchema for VersionPin {
    fn schema_name() -> Cow<'static, str> {
        "VersionPin".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "The hydo the project was made for: \"0.3\" (that release or a newer one of the same major; an older hydo refuses), \"0.3.1\", or \">=0.3\" (at least that release, of any major).",
            "type": ["string", "number"],
        })
    }
}

/// A command: an argv list (exec'd, no shell), or a shell command string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandLine {
    Shell(Text),
    Argv(Vec<Text>),
}

impl Default for CommandLine {
    fn default() -> Self {
        CommandLine::Shell(Text::default())
    }
}

impl<'de> Deserialize<'de> for CommandLine {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let bad = |v: &Value| {
            D::Error::custom(format!(
                "an argv list of strings (exec'd, no shell) or a shell command string, not {}",
                repr(v)
            ))
        };
        match Value::deserialize(d)? {
            Value::String(s) => Ok(CommandLine::Shell(Text::Str(s))),
            Value::Number(n) if n.is_i64() || n.is_u64() => Ok(CommandLine::Shell(Text::Int(n))),
            Value::Array(a) => {
                let mut out = Vec::new();
                for x in &a {
                    match x {
                        Value::String(s) => out.push(Text::Str(s.clone())),
                        Value::Number(n) if n.is_i64() || n.is_u64() => {
                            out.push(Text::Int(n.clone()))
                        }
                        _ => return Err(bad(&Value::Array(a.clone()))),
                    }
                }
                Ok(CommandLine::Argv(out))
            }
            other => Err(bad(&other)),
        }
    }
}

impl Serialize for CommandLine {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            CommandLine::Shell(x) => x.serialize(s),
            CommandLine::Argv(a) => a.serialize(s),
        }
    }
}

impl JsonSchema for CommandLine {
    fn schema_name() -> Cow<'static, str> {
        "CommandLine".into()
    }
    fn json_schema(g: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "An argv list (exec'd, no shell), or a shell command string.",
            "anyOf": [
                g.subschema_for::<Text>(),
                {"type": "array", "items": g.subschema_for::<Text>()},
            ]
        })
    }
}

// ------------------------------------------------------------------ fixed sets of values

choice!(
    /// How the services reach each other.
    Network { Loopback = "loopback", Bridge = "bridge" }
);
choice!(
    /// What a workload is: a system under a stream of requests, or a test program (M205).
    WorkloadKind { System = "system", Test = "test" }
);
choice!(
    /// Which pages of `browser:` get a screenshot (Milestone 254): those that end their test with
    /// a busy or error element, every page at the end of its test, or every page compared with
    /// its reference.
    BrowserScreens { Failures = "failures", All = "all", Compare = "compare" }
);
choice!(
    /// The guest CPU level (x86_64 only).
    CpuLevel { V2 = "v2", V3 = "v3" }
);
choice!(
    /// A guest kernel variant (Milestone 256).
    KernelVariant { Containers = "containers" }
);
choice!(
    /// Where an arm64 image keeps its root file system (Milestone 284).
    RootPlace { Memory = "memory", Disk = "disk" }
);
choice!(
    /// A fault kind the explorer may use.
    FaultKind {
        Kill = "kill",
        Pause = "pause",
        Network = "network",
        Oneway = "oneway",
        Cut = "cut",
        Clock = "clock",
        Disk = "disk",
        Freeze = "freeze",
        Protocol = "protocol",
        Corrupt = "corrupt",
        Powerloss = "powerloss",
        Term = "term",
    }
);
choice!(
    /// What kind of property an invariant is.
    InvariantType {
        Always = "always",
        AlwaysOrUnreachable = "always_or_unreachable",
        Eventually = "eventually",
    }
);
choice!(
    /// Where an eventually property's deadline counts from.
    Anchor { Heal = "heal", Start = "start", Commands = "commands" }
);
choice!(
    /// A ready-made history checker.
    HistoryType {
        Linearizable = "linearizable",
        ListAppend = "list-append",
        Messages = "messages",
        // Milestone 571 (tentative number): an app's own HTTP API, judged per object
        // (`hydo-drive api`; docs/design/api-consistency.md).
        ApiConsistency = "api-consistency",
    }
);
choice!(
    /// type: messages: how consumers acknowledge deliveries.
    MsgAcknowledgement {
        Explicit = "explicit",
        OnReceive = "on-receive",
        None = "none",
    }
);
choice!(
    /// type: messages: whether time-dependent claims judge pairs whose interval contains a T=
    /// clock step (undecided: they are counted, never judged).
    MsgClockSteps { Undecided = "undecided", Strict = "strict" }
);
choice!(
    /// type: messages: what delivery the system claims.
    MsgDelivery {
        None = "none",
        AtMostOnce = "at-most-once",
        AtLeastOnce = "at-least-once",
        ExactlyOnce = "exactly-once",
    }
);
choice!(
    /// type: messages: whether a message may be stored twice.
    MsgDuplicates { Allowed = "allowed", Forbidden = "forbidden" }
);
choice!(
    /// type: messages: what a deduplication window compares.
    MsgDedupBy { DedupId = "dedup-id", Message = "message" }
);
choice!(
    /// type: messages: whether an acknowledged message may come again.
    MsgAfterAck { Allowed = "allowed", NoRedelivery = "no-redelivery" }
);
choice!(
    /// type: messages: whether a message may be processed (acknowledged and accepted) twice.
    MsgProcessing { Any = "any", Once = "once" }
);
choice!(
    /// type: messages: no claim.
    MsgNone { None = "none" }
);
choice!(
    /// type: messages: the lease each delivery records (v=).
    MsgPerDelivery { PerDelivery = "per-delivery" }
);
choice!(
    /// type: messages: the order the system claims.
    MsgOrderKind {
        None = "none",
        Fifo = "fifo",
        FifoBlocking = "fifo-blocking",
        Log = "log",
        Causal = "causal",
    }
);
choice!(
    /// type: messages: the scope of an order claim.
    MsgOrderScope { Key = "key", Channel = "channel" }
);
choice!(
    /// type: messages: whether the items of one send are in order.
    MsgBatch { Ordered = "ordered", Unordered = "unordered" }
);
choice!(
    /// type: messages: when a message may be delivered.
    MsgDelay { None = "none", PerMessage = "per-message" }
);
choice!(
    /// type: messages: whether every group that must receive a message receives it.
    MsgFanOut { None = "none", EveryGroup = "every-group" }
);
choice!(
    /// type: messages: whether two members of a group may hold one message at once.
    MsgMembers { Any = "any", Exclusive = "exclusive" }
);
choice!(
    /// type: messages: whether every acknowledged send ends as acknowledged.
    MsgAckedOutcome { None = "none", Success = "success" }
);
choice!(
    /// type: messages: whether the read-back records each operation's effect.
    MsgEffect { None = "none", Recorded = "recorded" }
);
choice!(
    /// type: messages: how many effects one request id may have.
    MsgEffects { Any = "any", AtMostOne = "at-most-one" }
);
choice!(
    /// type: messages: the queue the sends and receives are linearizable as.
    MsgLinearizable {
        None = "none",
        Fifo = "fifo",
        Unordered = "unordered",
    }
);
choice!(
    /// type: messages: every channel.
    MsgAllChannels { All = "all" }
);
choice!(
    /// The object a linearizable history is checked against.
    HistoryModel { Register = "register", Cas = "cas" }
);
choice!(
    /// What a key holds before the first write.
    HistoryInitial { Nil = "nil", Any = "any" }
);
choice!(
    /// The consistency level a list-append history is checked against.
    Consistency {
        StrictSerializable = "strict-serializable",
        StrongSessionSerializable = "strong-session-serializable",
        Serializable = "serializable",
        StrongSnapshotIsolation = "strong-snapshot-isolation",
        StrongSessionSnapshotIsolation = "strong-session-snapshot-isolation",
        SnapshotIsolation = "snapshot-isolation",
    }
);
choice!(
    /// A fake outside service's protocol.
    FakeProtocol { Http = "http", Grpc = "grpc" }
);
choice!(
    /// The catalog entry of an emulator.
    EmulatorKind { Stripe = "stripe", Smtp = "smtp", S3 = "s3" }
);
choice!(
    /// A fault proxy's protocol.
    ProxyProtocol { Http = "http", Grpc = "grpc", Tcp = "tcp" }
);
choice!(
    /// When a service starts: once every service before it is ready, or once each has started.
    StartAfter { Ready = "ready", Started = "started" }
);
choice!(
    /// Whose wall clock a service reads (Milestone 372): `own` starts it under hydo-clock, so that
    /// `T=<svc>@<at>:<change>` steps it or makes it drift while the other services keep the
    /// guest's clock.
    ServiceClock { Own = "own" }
);
choice!(
    /// Which log lines are error lines.
    ErrorLevel { Error = "error", Warning = "warning" }
);
choice!(
    /// How a service's log is read.
    ErrorFormat { Auto = "auto", Redis = "redis", None = "none" }
);
choice!(
    /// When a composed command runs.
    CommandKind {
        First = "first",
        ParallelDriver = "parallel_driver",
        SerialDriver = "serial_driver",
        SingletonDriver = "singleton_driver",
        Anytime = "anytime",
        Eventually = "eventually",
        Finally = "finally",
    }
);
choice!(
    /// When a composed check runs. linearizable, list_append and list-append are retired here
    /// (they are history checks: top-level `checks:`); format 1 still reads them, and `hydo
    /// migrate` moves them.
    TestCheckKind {
        Final = "final",
        Always = "always",
        Eventually = "eventually",
        Linearizable = "linearizable",
        ListAppend = "list_append",
        ListAppendDash = "list-append",
    }
);

impl TestCheckKind {
    /// A kind that is a history check written in `test.checks` (retired in format 1).
    pub fn is_history(self) -> bool {
        matches!(
            self,
            TestCheckKind::Linearizable | TestCheckKind::ListAppend | TestCheckKind::ListAppendDash
        )
    }
}

// ------------------------------------------------------------------ the document

/// A hydo project, format 1: what runs in the guest, the workload, the properties, the faults that
/// make sense, and the test composer's plan. Experimental until hydo 1.0; within format 1 keys are
/// only added. String values may contain {{param}} references (params:).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
#[schemars(title = "hydo project (format 1)")]
pub struct Project {
    /// The project format: 1. A document without format: is read as format 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("const" = 1))]
    pub format: Option<u64>,
    /// The hydo the project was made for (checked against hydo's own version).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hydo_version: Option<VersionPin>,
    /// The project's name: lowercase letters, digits and '-'.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest: Option<Guest>,
    /// loopback (default): one network for everything; bridge: each service in its own network
    /// namespace at its addr:.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<Param<Network>>,
    /// What goes on the read-only root filesystem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<Root>,
    /// The read-write data disk, mounted on /data: the fault target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Data>,
    /// The test client on a small partition of its own (Milestone 409): the hydo/ folder's
    /// files, the test composer's plan and client.files. A build that changes only these files
    /// keeps the root and data partitions and writes the new client partition in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Client>,
    /// Exported to every command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, Scalar>>,
    /// Shell helpers, sourced before every command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<Text>,
    /// Build parameters: {{name}} in any string value is replaced by the default here or by
    /// `hydo build --set name=value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<IndexMap<String, Option<Scalar>>>,
    /// Build parameters whose values `hydo explore --configs` explores (Milestone 299): one image
    /// per combination of values, each explored with the same seeds, and a table of the failures
    /// found with each value. Each key is a parameter of params:; its default comes first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configs: Option<IndexMap<String, ConfigSetting>>,
    /// The long-running processes, started in dependency order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<Service>>,
    /// Named sets of services (the nodes of a cluster) that fault tokens aim at as a whole:
    /// K=<group>.majority@..., P=<group>.primary@..., N=<group>.halves@... (MANIFEST.md
    /// "Groups of services").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<Group>>,
    /// Run once after every service is ready, before the snapshot every schedule starts from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provision: Option<Text>,
    /// The workload in numbered steps (with test commands: only steps and timeout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workload: Option<Workload>,
    /// Durability settings the explorer may relax.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knobs: Option<Vec<Knob>>,
    /// Properties as shell commands, run by the init.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invariants: Option<Vec<Invariant>>,
    /// Ready-made checkers of recorded histories, run on the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Vec<HistoryCheck>>,
    /// The fault kinds that make sense for this project (default: all but freeze and protocol).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faults: Option<Vec<Param<FaultKind>>>,
    /// Payload strings that mark the packets a freeze sweep tries first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freeze_match: Option<FreezeMatch>,
    /// Fake outside services, served and recorded in the guest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fakes: Option<Vec<Fake>>,
    /// Fault proxies in front of real services.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxies: Option<Vec<Proxy>>,
    /// Ready-made emulators of outside services (Milestone 242, docs/design/emulators.md): one
    /// entry runs a pinned emulator (a Docker/OCI image, fetched by `hydo build`) as a service,
    /// with a fault proxy of the same name in front of it, so that `H=` faults and the record
    /// work as for a fake. Its service keeps the explorer's other faults off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulators: Option<Vec<Emulator>>,
    /// A web application tested through its own Playwright tests (Milestone 253,
    /// docs/design/web-apps.md): the tests run unchanged in a pinned Playwright image (fetched by
    /// `hydo build`) as the workload, and hydo watches the pages for uncaught errors, spinners
    /// that stay, failed requests that the page never shows, and texts such as NaN. Needs
    /// `network: bridge`; it writes the workload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<Browser>,
    /// Error logs as findings: true, or a mapping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<ErrorsSetting>,
    /// The programs carry BUGGIFY fault points (the schedule token B= sets them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buggify: Option<bool>,
    /// Numbers the system's output reports that say how close a run came to failing: `hydo
    /// explore --steer <id>` keeps the schedules that came closest and changes them a little
    /// (docs/design/steered-search.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer: Option<Vec<SteerValue>>,
    /// Times a clock fault may step the guest's clock to, in the schedule language's form
    /// (`@HH:MM[:SS]`, `@:MM[:SS]`, `@hour`, `@day`, `@month`, `@year`, each with an optional
    /// offset such as `+10m` or `-2s`; UTC): `hydo explore` draws `T=<at>:<point>` among its
    /// clock steps, so a time of day or a calendar boundary that the system acts on is reached
    /// (MANIFEST.md "Clock steps to a time").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_points: Option<Vec<Text>>,
    /// Measure the workload's work for performance tests (Milestone 237): each run's
    /// `result.json` gets `perf`, and `hydo perf compare` compares two runs. On hvx the count is
    /// the guest's retired branches, exact and the same in every run of one image; on KVM and the
    /// Mac it is VM exits, which do not count CPU work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perf: Option<PerfSpec>,
    /// Function contracts (Milestone 241): programs of `root.files` whose sources carry
    /// `// hydo: requires ...` and `// hydo: ensures ...` comments next to functions. `hydo
    /// build` compiles them with each program's debug information into `<image>.contracts.json`,
    /// and the engine checks them at every call (docs/design/contracts.md; MANIFEST.md
    /// "Function contracts").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contracts: Option<Vec<ContractProgram>>,
    /// The test composer's plan (the hydo/ folder fills it too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<Test>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Guest {
    /// Guest RAM in MiB: 256..8192 (every engine; the host needs that much free per running guest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 1024))]
    pub ram_mib: Option<i64>,
    /// Unix seconds the realtime clock starts at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 1767225600))]
    pub clock_start: Option<i64>,
    /// After a power cut the recovery boot's clock continues from the cut plus this many seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_after_cut: Option<i64>,
    /// After a power cut the recovery boot's $HYDO_OUTCOMES starts with the first boot's last
    /// outcome of every id (without it the file starts empty there). On by default for images
    /// built at fingerprint epoch 6 and later; an image built earlier keeps it off (the schema's
    /// default is that of the released format). false: the file starts empty there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub outcomes_after_cut: Option<bool>,
    /// After a power cut the recovery boot has the files of the run's folder (/tmp/hydo) that the
    /// test's commands and checks name, as the first boot left them at the cut: a sign-in, a
    /// token or the last value a check saw (without it /tmp is empty there, as on a real machine).
    /// On by default for images built at fingerprint epoch 10 and later; an image built earlier
    /// keeps it off (the schema's default is that of the released format). false: no file is
    /// carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub files_after_cut: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "v2"))]
    pub cpu: Option<Param<CpuLevel>>,
    /// x86_64: the guest's CPUID describes a fixed cache hierarchy (32 KiB L1 data and
    /// instruction caches, a 256 KiB L2, an 8 MiB L3), the same on every host and engine. On by
    /// default for images built at fingerprint epoch 2 and later; an image built earlier keeps it
    /// off. false: the cache leaves are empty, and at cpu v3 the glibc 2.28 of Red Hat Enterprise
    /// Linux 8 and its rebuilds (AlmaLinux 8, Rocky Linux 8, UBI 8) crashes in memcpy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub cpu_cache: Option<bool>,
    /// A guest kernel variant. containers: on the Mac and KVM engines the image boots a kernel
    /// with what containers and Kubernetes need (namespaces, seccomp, the memory and pids
    /// controllers, overlayfs, connection tracking, NAT, iptables, nftables, ipsets), all built
    /// in. hvx boots its one kernel, which has all of it, the network parts as modules that the
    /// image loads itself. Without the key, the engine's usual kernel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel: Option<KernelVariant>,
    /// Where the Mac engine's image keeps its root file system. memory: the whole root is the
    /// initramfs, in guest RAM (the default without browser:). disk: a read-only ext4 file system
    /// on the image's disk, which a small initramfs mounts (the default with browser:), so a root
    /// of gigabytes fits. The x86_64 engines always boot the root from the disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<RootPlace>,
    /// A guest program may ask for a reboot with the console line HYDO-REBOOT: hydo shuts the
    /// guest down cleanly, starts a new boot of the same machine with the disks' bytes, and goes
    /// on with the next workload step (docs/design/devices.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub reboot: Option<bool>,
    /// Disks beside the main disk, each with a write cache of its own: /dev/vdb, /dev/vdc, ...
    /// in this order, empty at the first boot (the Mac and KVM engines; docs/design/devices.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disks: Option<Vec<GuestDisk>>,
    /// The KVM engine interrupts guest code that runs without a VM exit after a count of its
    /// user-mode conditional branches, a point the guest alone fixes, so a loop that waits for
    /// another thread gives way (an Intel host with a counter of the guest's branches; the Mac
    /// engine refuses the image; docs/design/exit-free-loops.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub branch_tick: Option<bool>,
    /// Each read of the guest's clock first moves it by a seeded amount of up to 640 ns (hvx) or
    /// 1,023 ns (KVM), the same in every run of a schedule, so programs that gather entropy from
    /// timing start: Go's FIPS mode (GODEBUG=fips140=on) and AWS-LC's (aws-lc-rs with its fips
    /// feature). Without it every read moves the clock by the same step, and their entropy tests
    /// stop the program. hvx needs a module of Milestone 454 or later; arm64 images ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub clock_jitter: Option<bool>,
    /// The KVM engine's clock also moves 2 ns for each user-mode conditional branch the guest
    /// retired since its last exit, so a program that measures its own speed (a hashing
    /// benchmark at start) finishes in seconds instead of hours. It needs an Intel host with a
    /// counter of the guest's branches, as guest.branch_tick does; hvx ignores it (its clock
    /// already counts the guest's branches) and arm64 images ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub work_clock: Option<bool>,
    /// hydo mounts the cgroup2 file system on /sys/fs/cgroup at the start of every boot, as a
    /// container runtime does, so a program that reads /proc/self/cgroup at start finds its
    /// cgroup. On by default for images built at fingerprint epoch 4 and later; an image built
    /// earlier keeps it off. false: the guest starts without the mount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub cgroup2: Option<bool>,
    /// The hvx engine boots the guest kernel with its TSC as the clock (`tsc=reliable`, and a
    /// virtual TSC that moves 1 us per step), so the guest's clocks follow the virtual TSC
    /// exactly, read in steps of 2 us. Without it the guest kernel keeps time with
    /// refined-jiffies, which counts a tick as 999,848 ns while its timer is set 1 ms apart: the
    /// gap grows by 152 ns a tick, and a guest that keeps its CPU busy late in a long run finds
    /// its clock nearly stopped. On by default for x86_64 images built at fingerprint epoch 5 and
    /// later; an image built earlier keeps it off. The Mac and KVM engines ignore the key
    /// (Milestones 319 and 323; MANIFEST.md, "The guest's timer tick on hvx").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub exact_tick: Option<bool>,
    /// Every command that hydo starts in the guest (the workload's, the checks', a service's
    /// own) gets PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin in its
    /// environment, so a program that such a command starts finds the guest's programs, hydo-oci
    /// among them, by name. Without it the commands have no PATH: busybox's shell finds the
    /// programs, but Go's exec.Command("hydo-oci") does not. Off by default for images built at
    /// fingerprint epoch 5 and earlier, because the variable is in guest RAM and so in every
    /// fingerprint (Milestone 348); on for images built at epoch 6 and later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub path: Option<bool>,
    /// Every command (checks, workload commands, provisioning) gets `$HYDO_FAULTS`, a file with
    /// one line for every fault that hydo made so far in this run and for every end of one: its
    /// kind (kill, restart, pause, clock, power-loss, ...), its target, the workload step, and the
    /// guest's wall clock and uptime just before and just after it; for a clock step the change,
    /// for a service with `clock: own` that service's offset. The host's checks see the same
    /// lines as `HYDO-FAULT` console records. A check can then judge a result by what was done
    /// to the system, without marks of its own (Milestone 415; `hydo guide checks`). Off by
    /// default: the file and its commands change every fingerprint of the image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub faults_file: Option<bool>,
    /// After a verdict that is not OK, the host controller reads the end of each service's log
    /// (its last 16 KiB) into the run's directory, `logs/<service>.log`, so the crash behind a
    /// violation can be read without a replay (Milestone 428). The reads come after the verdict,
    /// so they change the fingerprint of every run that fails. The default for images built at
    /// the fingerprint epoch 8 and later; an image built earlier keeps the runs it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub violation_logs: Option<bool>,
    /// hydo writes /etc/resolv.conf into the guest and every image service, so a lookup of a
    /// name that /etc/hosts lacks fails at once, as behind Docker's embedded DNS server, instead
    /// of waiting 5 s for a DNS server that the guest does not have (Milestone 431). The default
    /// for images built at the fingerprint epoch 8 and later; an image built earlier keeps its
    /// bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolv_conf: Option<bool>,
    /// A readiness check runs `hydo-oci <service>` of its own service as the service's user, as
    /// Docker runs a healthcheck inside the container, not as root (Milestone 431). The default
    /// for images built at the fingerprint epoch 8 and later; an image built earlier keeps the
    /// runs it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_as_user: Option<bool>,
    /// hydo's /etc/hosts (the guest's and each image service's own) names the guest's host name
    /// (`hvm` on the Mac, `(none)` on hvx and KVM) at 127.0.1.1, so a program that looks up its
    /// own host name finds it, as Docker writes each container's name into its /etc/hosts
    /// (Kafka's broker stops with `UnknownHostException` without it). An /etc/hosts of
    /// `root.text` stays as written. The default for images built at the fingerprint epoch 9 and
    /// later; an image built earlier keeps its bytes (Milestone 482).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosts_own_name: Option<bool>,
    /// With network: bridge, each service has a host name of its own (`uname -n`): its
    /// `hostname:`, else the name of its address in the manifest's own /etc/hosts (its name
    /// when that line has it, else the line's first name), else its name, which hydo's
    /// /etc/hosts names at the service's address, as Docker gives each container its own host
    /// name. A cluster member that sends its peers its own host name (Kafka's brokers with a
    /// listener without an address, Erlang's node names) then sends one that they reach. Not
    /// with network: loopback, where every service has the guest's one host name. The default
    /// for images built at the fingerprint epoch 9 and later (Milestones 488 and 492).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_hostnames: Option<bool>,
    /// Each service's network namespace (network: bridge), or the guest's (network: loopback),
    /// gets the two kernel settings that Docker sets in every container's before the services
    /// start: `net.ipv4.ip_unprivileged_port_start=0`, so a program that runs as a user that is
    /// not root may listen on a port below 1024 (Caddy as www-data on port 80), and
    /// `net.ipv4.ping_group_range=0 2147483647`, so every user may ping. A service's own
    /// `sysctls:` come after them. The default for images built at the fingerprint epoch 10 and
    /// later; an image built earlier keeps the runs it had (Milestone 512, tentative number).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_sysctls: Option<bool>,
    /// Each image service's programs get the variable HOSTNAME with the host name they run
    /// under, as Docker gives every container, unless the image or the service's env: sets it
    /// (a supervisord configuration that names `%(ENV_HOSTNAME)s` needs it). The default for
    /// images built at the fingerprint epoch 10 and later; an image built earlier keeps its bytes
    /// (Milestone 512, tentative number).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname_env: Option<bool>,
    /// The Mac and KVM engines boot the guest with a kernel that has per-process I/O
    /// accounting, so the guest has /proc/<pid>/io, which some programs read at start (brpc in
    /// Typesense stops without it). The default for images built at fingerprint epoch 7 and
    /// later; an image built earlier keeps the kernels it was built for. false: the guest
    /// kernels of epoch 6, without the file, and their timing. hvx's guest kernel always has the
    /// file (Milestone 376).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub proc_io: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// One added disk of `guest.disks`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct GuestDisk {
    /// A letter, then letters, digits and -, at most 16 bytes.
    pub name: String,
    /// Whole MiB in [1, 4096].
    pub size_mib: i64,
    /// volatile: writes wait in the disk's cache until a flush of that disk, and a power cut
    /// loses them; none: every write is durable at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "volatile"))]
    pub cache: Option<DiskCache>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// The write cache of an added disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DiskCache {
    Volatile,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Root {
    /// Default: 1.3 x the content, rounded up to 64 MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_mib: Option<i64>,
    /// Nix store paths; each full closure is copied to the same path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nix: Option<Vec<Text>>,
    /// Host files or directories copied into the guest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<RootFile>>,
    /// Small files written inline: guest path -> content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<IndexMap<String, Text>>,
    /// Empty directories to create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirs: Option<Vec<Text>>,
    /// Image services with the same image (by config digest) share one unpacked tree; each still
    /// has its own mount of it, with its own /tmp, /data, volumes and tmpfs mounts. Off by
    /// default (it changes the image's bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub share_images: Option<bool>,
    /// Timestamp-checked Python bytecode caches (__pycache__/*.pyc) get the image's fixed file
    /// time and their source's size in their header, so Python uses them instead of compiling
    /// the sources again in every run. On by default (images built at fingerprint epoch 2 and
    /// later); false leaves the caches as the image has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub fix_pyc: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// `client:` (Milestone 409): the files of the test client on their own partition, mounted
/// read-only on /hydo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Client {
    /// true: the hydo/ folder's files, the test composer's plan and client.files go on a
    /// partition of their own, mounted read-only on /hydo. Off by default (it changes the
    /// image's bytes and the timing of its runs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub partition: Option<bool>,
    /// The client's programs and files, as root.files: each one on the client partition, and
    /// a symbolic link at its dst in the root (a dst under /hydo/ is the file itself).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<RootFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct RootFile {
    /// Relative to the manifest, or ~ / absolute.
    pub src: Text,
    /// The guest path.
    pub dst: Text,
    /// Octal permission bits, e.g. "0755".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Text>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Data {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 512))]
    pub size_mib: Option<i64>,
    /// ext4 mount options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "rw"))]
    pub mount: Option<Text>,
    /// Created under /data on every mount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dirs: Option<Vec<Text>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Service {
    /// [a-z][a-z0-9_]*: also the name fault tokens use (K=<name>@...).
    pub name: String,
    /// Runs in the foreground (an image service: replaces the image's Cmd; a list = argv).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmd: Option<CommandLine>,
    /// Run before every start (also restarts and crash recovery).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Text>,
    /// Exit 0 = ready; polled once per second. `tcp:<port>` (or `tcp:<host>:<port>`): ready when
    /// a connect to the port succeeds; the host defaults to `addr:`, else 127.0.0.1.
    pub ready: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 120))]
    pub ready_timeout: Option<i64>,
    /// Seconds that the readiness check may go on past `ready_timeout` while the service's
    /// output still grows (a first start's migrations), a minute at a time (Milestone 437).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_while_output: Option<i64>,
    /// The port network faults act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    /// The service's own address (loopback 127.x.y.z, or 10.89.x.y with network: bridge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<Text>,
    /// More names of the service in the default /etc/hosts, such as its Compose name `plane-db`
    /// beside the hydo name `plane_db` (Milestone 431). Not with a /etc/hosts of root.text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aliases: Option<Vec<Text>>,
    /// The service's own host name with `guest.service_hostnames` (network: bridge only),
    /// such as Compose's `hostname:` or its Compose name `kafka-1` beside the hydo name
    /// `kafka_1`; the default is the service's name (Milestone 488).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<Text>,
    /// Start after these services.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<Text>>,
    /// false: not started for the power-cut recovery check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub recovery: Option<bool>,
    /// What hydo does when the service's process ends by itself while the test runs, in Docker
    /// Compose's words: no (the default: it stays down until the heal), always, unless-stopped,
    /// on-failure, on-failure:<max>. Followed by agent images (MANIFEST.md "Restart policies").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<RestartPolicy>,
    /// true: the restart at the heal (after the faults, before workload.retry) may fail. If the
    /// service does not come back then, the run goes on without workload.retry; a power cut at
    /// the k-th flush (cf=) still reaches its recovery boot, which gives the verdict; without a
    /// cut the verdict is ERROR naming the service. Default false: a service that does not come
    /// back is at once ERROR (MANIFEST.md "A restart after the faults that may fail").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub restart_may_fail: Option<bool>,
    /// true: a one-shot job, such as a database migration, that other services run in their
    /// setup: before they start (`hydo compose` writes it for Docker Compose's
    /// service_completed_successfully). Its own process only idles, so hydo explore never draws
    /// a fault on it (MANIFEST.md "One-shot jobs").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub job: Option<bool>,
    /// When hydo starts this service: ready (the default) waits until every service before it in
    /// the start order passed its readiness check; started waits only until each of them was
    /// started, so a cluster whose readiness check needs its peers can start (Docker Compose's
    /// depends_on condition service_started). Every service is ready before provisioning and the
    /// workload either way (MANIFEST.md "Starting services together").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "ready"))]
    pub start_after: Option<Param<StartAfter>>,
    /// More log files the service writes besides its output (absolute paths; shell patterns such
    /// as /data/db/log/*.log are allowed). The diagnosis of a failed run and `hydo inspect logs`
    /// show their last lines too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logs: Option<Vec<String>>,
    /// A command that prints the state the service stored, for comparisons of two versions of
    /// the system (`hydo compare-versions`; Milestone 298): for example a SQL query or a scan of
    /// every key. After the verdict, in the boot that gives it, hydo runs it and reports each line
    /// of its output as `HYDO-STATE <service>: <line>`, at most 64 KiB (MANIFEST.md "State for
    /// comparisons").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<Text>,
    /// `own`: the service gets a wall clock of its own (Milestone 372). It starts under
    /// `/bin/hydo-clock`, and `T=<svc>@<at>:<change>` steps its clock (`T=n2@5:-30`,
    /// `T=n2@5:1500ms`) or makes it drift (`T=n2@0:200ppm`), while the other services and the
    /// checks keep the guest's clock (MANIFEST.md "One service's own clock"). x86_64 images
    /// only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ServiceClock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
    /// This service's error-log settings (needs the top-level errors:).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<ServiceErrors>,
    /// A Docker/OCI image file the service's files come from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageSource>,
    /// Which image in the file: a tag or sha256:<digest>.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_ref: Option<Text>,
    /// Replaces the image's Entrypoint (and drops its Cmd).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<CommandLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<Text>,
    /// Added to or overriding the image's Env.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, Option<Scalar>>>,
    /// A file of KEY=VALUE lines, relative to hydo.yaml, read when the image is built: its
    /// values are added to the image's Env before `env:`, which wins. It keeps values such as
    /// passwords out of hydo.yaml: `hydo k8s` writes one per service for its Secrets, in a
    /// folder that version control ignores (MANIFEST.md "Values from a file").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_file: Option<Text>,
    /// Bind, volume and tmpfs mounts of an image service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mounts: Option<Vec<Mount>>,
    /// true: the image service's root is writable, as a container's: a copy of the image on the
    /// data disk (its layer), kept when the service is killed and restarted, and after a power
    /// cut as far as it was flushed (MANIFEST.md "A writable root for image services").
    /// `overlay` (Milestone 434): the root is the image's tree, read-only, under an overlay
    /// file system whose writable layer on the data disk keeps only the changes, as a
    /// container's root under Docker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writable: Option<Writable>,
    /// Paths of the image to leave out of the service's root (Milestone 434), as a later
    /// layer that deletes them would: the build's tools and caches that the program does not
    /// run, so that the root fits the disk (MANIFEST.md "Paths left out of an image").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<Vec<String>>,
    /// true: the image service's program starts under a parent process of its own, which runs
    /// as the service's user, as a container's process 1 is the parent of the programs it
    /// starts (Milestone 428). A program that tells its parent with a signal that it is ready
    /// (gunicorn's `when_ready` sends SIGUSR1 to its parent) then runs unchanged: the parent
    /// ignores such a signal, passes SIGTERM, SIGINT and SIGQUIT on to the program, and ends
    /// as the program ends. Without it the program's parent is hydo's agent, which a program
    /// that runs as another user may not signal. The default for images built at the
    /// fingerprint epoch 8 and later (MANIFEST.md "The parent of an image service's program").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_parent: Option<bool>,
    /// true: the image service's program is process 1 of a PID namespace of its own, with its
    /// own `/proc`, as Docker starts a container (Milestone 443, tentative number). s6-overlay's
    /// `/init` (Karakeep's image and the images of linuxserver.io) stops unless it is process 1.
    /// The program's parent stays in the guest's PID namespace, so every fault reaches the
    /// service as before, and the end of the program ends every process of the namespace, as
    /// the end of a container does. The image then boots the Mac and KVM kernels for containers
    /// (MANIFEST.md "Process 1 of its own PID namespace").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid_namespace: Option<bool>,
    /// The resource limits the service's process starts with, as Compose's `ulimits:` (Milestone
    /// 428): each limit (`nofile`, `nproc`, `memlock`, `stack`, `core`, ...) one number for the
    /// soft and the hard limit, or `soft:` and `hard:`; -1 is no limit. Sizes are in bytes, as
    /// Docker passes them (MANIFEST.md "Resource limits").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ulimits: Option<IndexMap<String, Ulimit>>,
    /// Kernel settings for the service, as Compose's `sysctls:` (Milestone 512, tentative
    /// number): each name (`net.core.somaxconn`) with its value. hydo writes them before the
    /// services start: a `net.` setting in the service's own network namespace (network:
    /// bridge), every other one in the guest's, which every service shares. A setting that the
    /// guest kernel lacks is left out with a line in the run's log; a write that the kernel
    /// refuses ends the run with an ERROR (MANIFEST.md "Kernel settings").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sysctls: Option<IndexMap<String, Scalar>>,
    /// Where the service keeps its data, for the faults that hit one service's storage
    /// (MANIFEST.md "Storage faults of one service"): a directory under /data (G= corrupts files
    /// there), or {dir:, size_mib:} to make that directory the service's own file system on the
    /// data disk (L=, a power loss of this service alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<Storage>,
    /// The name of the version that cmd:, setup: and ready: run (needed with versions:). An
    /// upgrade token (U=<name>@<at>:<version>) switches the service to another version and back
    /// (MANIFEST.md "Versions of a service and upgrades").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<Text>,
    /// The other versions of the service an upgrade token can switch it to, each with the
    /// commands that differ from the service's own. Every command of the service sees the name
    /// of the version it runs as $HYDO_VERSION.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions: Option<Vec<ServiceVersion>>,
}

/// Another version of a service (`services[].versions`, Milestone 238).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ServiceVersion {
    /// The version's name, as U= writes it: a letter or digit, then letters, digits, '.', '_'
    /// and '-' (3.6.0, 3.6.0-rc.2, v2).
    pub name: Text,
    /// The command this version runs (default: the service's cmd:).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmd: Option<Text>,
    /// Run before every start of this version (default: the service's setup:).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Text>,
    /// This version's readiness check (default: the service's ready:).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
    /// For a service with image: (Milestone 392): the Docker/OCI image file this version runs;
    /// an upgrade starts it on the service's data, mounts and settings. Every version of an
    /// image service has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageSource>,
    /// Which image in this version's file: a tag or sha256:<digest>.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_ref: Option<Text>,
    /// Replaces this version's image's Entrypoint (default: the service's entrypoint:).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<CommandLine>,
    /// Added to or overriding the service's env: for this version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, Option<Scalar>>>,
}

/// One limit of a service's `ulimits:` (Milestone 428).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a whole number (-1: no limit), or a mapping with soft: and hard:"
)]
pub enum Ulimit {
    Both(i64),
    Pair(UlimitPair),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping with soft: and hard:")]
pub struct UlimitPair {
    /// The limit a process can raise up to the hard one (-1: no limit).
    pub soft: i64,
    /// The highest the soft limit may go (-1: no limit).
    pub hard: i64,
}

/// `services[].writable`: true or false, or `overlay` (Milestone 434).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, expecting = "true, false or overlay")]
pub enum Writable {
    Bool(bool),
    Mode(WritableMode),
}

/// The writable root that keeps only the changes (Milestone 434).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WritableMode {
    #[serde(rename = "overlay")]
    Overlay,
}

/// In the schema a boolean or a string: format 1 only gains the kind of value, and the check
/// (`validate.rs`) takes `overlay` as the one string.
impl JsonSchema for Writable {
    fn schema_name() -> Cow<'static, str> {
        "Writable".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["boolean", "string"] })
    }
}

/// A service's storage: the directory under /data, or the directory with its own file system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a directory under /data, or a mapping with dir: and size_mib:"
)]
pub enum Storage {
    Dir(String),
    Own(StorageSpec),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct StorageSpec {
    /// The directory, relative to /data (or starting with /data/).
    pub dir: String,
    /// The size of the service's own file system (a partition of the data disk, ext4 with a
    /// journal, mounted on the directory), 40 to 3072 MiB. Without it the directory stays on the
    /// shared data file system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_mib: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A Docker/OCI image: a `docker save` tar or an OCI layout directory, or one per architecture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "an image path, or a mapping x86_64: / arm64: of image paths"
)]
pub enum ImageSource {
    Path(String),
    PerArch(ImagePerArch),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ImagePerArch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x86_64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm64: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Mount {
    /// A guest path (bind or volume); or give tmpfs: true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<Text>,
    /// The path in the image, or "~" for a tmpfs on the home of the service's user.
    pub dst: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmpfs: Option<bool>,
    /// Copy the image's files into src on first use (a volume).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_up: Option<bool>,
    /// `user` (the service's user and group) or `<uid>[:<gid>]`: an empty src folder gets this
    /// owner at the mount, after copy_up (a bind folder of a service that is not root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Text>,
    /// tmpfs size, e.g. 64m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Text>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Workload {
    /// `system` (the default): the workload drives a system through numbered steps, and faults
    /// are placed at steps. `test` (added in M205): the workload runs a test program (a unit or
    /// integration test, often once, in step 0); the explorer then takes one step, draws no
    /// service faults unless `faults:` lists them, and classes a failure as `test-failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "system"))]
    pub kind: Option<Param<WorkloadKind>>,
    /// Faults are placed at step numbers (1..1000; with test commands: rounds, default 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<i64>,
    /// Runs steps [HYDO_FROM, HYDO_TO); not with test commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Text>,
    /// Runs after the faults heal (no power cut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<Text>,
    /// Seconds per run/retry call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 300))]
    pub timeout: Option<i64>,
    /// A pgrep -f pattern telling whether a request is in flight (default: run's first word).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Knob {
    /// One capital letter, not a built-in schedule token.
    pub token: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<Text>,
    /// The value the image starts with (the safe one).
    pub default: Text,
    /// Sets the value $HYDO_VALUE.
    pub set: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Scalar>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe: Option<Scalar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// One service's name, or a list of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "a service's name, or a list of services' names")]
pub enum ServiceNames {
    One(String),
    Many(Vec<String>),
}

/// A build parameter that `hydo explore --configs` explores (Milestone 299).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ConfigSetting {
    /// The values to explore, each once. The parameter's default (params:) comes first, listed
    /// here or not.
    pub values: Vec<Scalar>,
    /// The service whose configuration the parameter is (a name of services:), or a list of
    /// them (the nodes of a cluster that share one configuration file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceNames>,
    /// Where the project documents the setting (a link or a file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<Text>,
    /// The values whose documentation says they weaken a promise, each with that note. A failure
    /// found only with such values is reported as the setting's documented trade-off, not as a
    /// bug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tradeoff: Option<IndexMap<String, Text>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Invariant {
    /// [A-Za-z0-9_.-]+, unique among invariants and checks.
    pub id: Text,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "always"))]
    pub kind: Option<Param<InvariantType>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<Text>,
    /// Exit 0 = holds, 1 = violated, 2 = could not be evaluated now.
    pub cmd: Text,
    /// Also check every this many seconds of guest time during the workload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<i64>,
    /// Check at the end (default: true unless every: is given).
    #[serde(rename = "final", default, skip_serializing_if = "Option::is_none")]
    pub final_: Option<bool>,
    /// type: eventually: the deadline in seconds of guest time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<i64>,
    /// type: eventually: the anchor of the deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "heal"))]
    pub after: Option<Param<Anchor>>,
    /// type: eventually: seconds between checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 1))]
    pub poll: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A history check: the workload records operations (hydo_hist), the host checks them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct HistoryCheck {
    pub id: Text,
    #[serde(rename = "type")]
    pub kind: Param<HistoryType>,
    /// The history the workload records under.
    pub history: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "register"))]
    pub model: Option<Param<HistoryModel>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "nil"))]
    pub initial: Option<Param<HistoryInitial>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "strict-serializable"))]
    pub consistency: Option<Param<Consistency>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<Text>,
    /// A shell command that reads the final state back into the history (type: messages: the
    /// drain, which reads every message at the end and records `drained <channel> <group>`).
    #[serde(rename = "final", default, skip_serializing_if = "Option::is_none")]
    pub final_: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
    /// type: messages: bundles of declarations (YAML files of the project, relative to the
    /// manifest), merged in order, then this entry's own keys; hydo build resolves them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<Vec<String>>,
    /// type: messages: how consumers acknowledge deliveries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "explicit"))]
    pub acknowledgement: Option<Param<MsgAcknowledgement>>,
    /// type: messages: a message may legitimately disappear this many milliseconds after it was
    /// sent (an excuse for a missing message, not a claim).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_ms: Option<i64>,
    /// type: messages: whether time-dependent claims judge pairs across a T= clock step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "undecided"))]
    pub clock_steps: Option<Param<MsgClockSteps>>,
    /// type: messages: what the system promises; every default claims nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claims: Option<MessageClaims>,
    /// type: messages: what the measures cover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measures: Option<MessageMeasures>,
}

/// type: messages: the claims (docs/design/messaging.md). Each claim is checked and reported on
/// its own, as `<check id>.<claim>`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MessageClaims {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "none"))]
    pub delivery: Option<Param<MsgDelivery>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicates: Option<MsgDuplicatesClaim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "allowed"))]
    pub after_ack: Option<Param<MsgAfterAck>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "any"))]
    pub processing: Option<Param<MsgProcessing>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<MsgLeaseClaim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<MsgOrderClaim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead_letter: Option<MsgDeadLetterClaim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<MsgDelayClaim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "none"))]
    pub fan_out: Option<Param<MsgFanOut>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "any"))]
    pub members: Option<Param<MsgMembers>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "none"))]
    pub linearizable: Option<Param<MsgLinearizable>>,
    /// Every acknowledged send ends in the final state that the check's `final:` reads back
    /// (`status` records): succeeded, or failed with an error the client causes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acked_outcome: Option<MsgAckedOutcomeClaim>,
    /// at-most-one: the read-back counts each request id's records (`f=<count>`), and an id with
    /// two or more breaks the claim, whatever answers its sends got.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "any"))]
    pub effects: Option<Param<MsgEffects>>,
}

/// none, success, or a mapping with client_errors: and effect:.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "none, success, or a mapping with client_errors: and effect:"
)]
pub enum MsgAckedOutcomeClaim {
    Word(Param<MsgAckedOutcome>),
    Spec(MsgAckedOutcomeSpec),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MsgAckedOutcomeSpec {
    /// The errors (`e=` of a status item) that the client causes, each a code or a pattern with
    /// `*`: a failed final state with one of them keeps the claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_errors: Option<Vec<Text>>,
    /// recorded: the read-back records whether each operation's effect is there (`f=1` or
    /// `f=0`), and a final state that contradicts it breaks the claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "none"))]
    pub effect: Option<Param<MsgEffect>>,
}

/// allowed, forbidden, or a deduplication window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "allowed, forbidden, or a mapping with by: and window_ms:"
)]
pub enum MsgDuplicatesClaim {
    Word(Param<MsgDuplicates>),
    Window(MsgDedupWindow),
}

/// Sends with one id within the window are stored once (window_ms: 0 means always).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MsgDedupWindow {
    pub by: Param<MsgDedupBy>,
    pub window_ms: i64,
}

/// none, or the lease's length.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "none, or a mapping with ms:")]
pub enum MsgLeaseClaim {
    Word(Param<MsgNone>),
    Lease(MsgLease),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MsgLease {
    /// Milliseconds, or per-delivery (each delivery records its lease as v=).
    pub ms: MsgLeaseLength,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "a number of milliseconds, or per-delivery")]
pub enum MsgLeaseLength {
    Ms(i64),
    PerDelivery(Param<MsgPerDelivery>),
}

/// An order kind, or a mapping with kind:, scope: and batch:.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "none, fifo, fifo-blocking, log, causal, or a mapping with kind:, scope: and batch:"
)]
pub enum MsgOrderClaim {
    Kind(Param<MsgOrderKind>),
    Spec(MsgOrder),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MsgOrder {
    pub kind: Param<MsgOrderKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "key"))]
    pub scope: Option<Param<MsgOrderScope>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "unordered"))]
    pub batch: Option<Param<MsgBatch>>,
}

/// none, or after how many deliveries without an acknowledgement a message stops (and where it
/// goes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "none, or a mapping with after: and to:")]
pub enum MsgDeadLetterClaim {
    Word(Param<MsgNone>),
    Spec(MsgDeadLetter),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MsgDeadLetter {
    pub after: i64,
    /// The dead-letter channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Text>,
}

/// none, per-message (each send records its delay as d=), or one delay for every message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "none, per-message, or a mapping with ms:")]
pub enum MsgDelayClaim {
    Word(Param<MsgDelay>),
    Ms(MsgDelayMs),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MsgDelayMs {
    pub ms: i64,
}

/// type: messages: what the measures cover.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct MessageMeasures {
    /// Also per window of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub windows: Option<bool>,
    /// The quantiles of every distribution, from 0 to 1 (hydo's YAML reads 0.5 as the text
    /// "0.5", which is taken as the number).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantiles: Option<Vec<MsgQuantile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<MsgChannels>,
}

/// A quantile: a number from 0 to 1, or its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "a number from 0 to 1")]
pub enum MsgQuantile {
    Number(f64),
    Text(String),
}

/// all, or a list of channels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "all, or a list of channel names")]
pub enum MsgChannels {
    All(Param<MsgAllChannels>),
    List(Vec<Text>),
}

impl Default for Param<HistoryType> {
    fn default() -> Self {
        Param::Value(HistoryType::Linearizable)
    }
}

impl Default for Param<EmulatorKind> {
    fn default() -> Self {
        Param::Value(EmulatorKind::Stripe)
    }
}

impl Default for Param<CommandKind> {
    fn default() -> Self {
        Param::Value(CommandKind::ParallelDriver)
    }
}

impl Default for Param<TestCheckKind> {
    fn default() -> Self {
        Param::Value(TestCheckKind::Final)
    }
}

/// Payload strings for the freeze sweep: a list, or replies:/requests: lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a list of payload strings, or a mapping with lists replies: and requests:"
)]
pub enum FreezeMatch {
    List(Vec<String>),
    Split(FreezeSplit),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct FreezeSplit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replies: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<Vec<String>>,
}

/// What a performance test measures (Milestone 237, `perf:`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct PerfSpec {
    /// Run each workload step as its own workload call and measure it (`step 3`), besides the
    /// whole workload. Without it the workload runs in one call, as without `perf:`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub steps: Option<bool>,
    /// The change in percent that `hydo perf compare` reports as a change; a smaller one reads
    /// as no change (hydo's YAML reads 0.5 as the text "0.5", which is taken as the number).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 0.5))]
    pub threshold: Option<PerfThreshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// One program with function contracts (Milestone 241).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ContractProgram {
    /// The program's path in the guest: a `dst` of `root.files`, whose `src` is the program
    /// with its debug information.
    pub program: String,
    /// The folders (or files) of the program's sources, relative to the manifest: every `.rs`,
    /// `.go`, `.c`, `.h`, `.cc` and `.cpp` file in them is read for `// hydo:` comments.
    pub sources: Vec<String>,
    /// Watch the program's error paths (Milestone 306, docs/design/error-paths.md): the bodies
    /// of Go's `if err != nil`, Rust's `Err` returns and arms, `?`, `unwrap()` and panics, and
    /// functions named for a retry, a recovery or a rollback. Each run records which of them
    /// ran; `// hydo: error path` and `// hydo: no error path` lines add and remove places. The
    /// Mac engine watches them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_paths: Option<bool>,
    /// Watch every function of the program (Milestone 394, docs/design/live-map.md): each
    /// function with code of its own, found in the debug information, gets a one-shot
    /// breakpoint at its first instruction. Each run records which functions ran and when, and
    /// `hydo explore --live` and `hydo report --live` show them as a map of the program's code.
    /// The Mac engine watches them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_functions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A percentage from 0 to 100, or its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "a percentage from 0 to 100")]
pub enum PerfThreshold {
    Number(f64),
    Text(String),
}

/// A number in the guest's console lines that says how close a run came to failing (Milestone
/// 209): the steered search's value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct SteerValue {
    /// [a-z][a-z0-9_.-]*: the name `hydo explore --steer` takes.
    pub id: String,
    /// A regular expression (Rust's regex syntax) over each console line; its first capture
    /// group (the whole match without a group) is the number. A run's value is the best match
    /// of all its lines.
    #[serde(rename = "match")]
    pub pattern: String,
    /// min: a smaller number is closer to failing; max: a larger one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "min"))]
    pub goal: Option<SteerGoal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

choice!(
    /// Which way a steered value is closer to failing.
    SteerGoal { Min = "min", Max = "max" }
);

/// A group of services that fault tokens select from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Group {
    /// [a-z][a-z0-9_]*: the name fault tokens use (K=<name>.majority@...).
    pub name: String,
    /// The members, services of this manifest, each once. Selectors count them in this order.
    pub services: Vec<Text>,
    /// A command that prints the service name of the group's current primary (leader) on its
    /// first line and exits 0; run in the guest when a fault aims at <name>.primary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<Text>,
    /// How the members come back after a fault killed two or more of them (Milestone 374):
    /// one-by-one (each after the one before is ready), or together (all started, then each
    /// one's readiness checked), for a cluster whose members get ready only with a quorum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "one-by-one"))]
    pub restart: Option<GroupRestart>,
    /// Which links between the members the explorer may cut with `network: bridge` (Milestone
    /// 374): depends_on (only those that name each other there, the default) or all (every two
    /// members, for a cluster whose nodes talk to each other).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "depends_on"))]
    pub links: Option<GroupLinks>,
    /// The system's own command that removes one member from the cluster, as an operator does
    /// (Milestone 401): `J=<group member>@<at>` runs it in the guest before step at, with the
    /// member's service name in `$HYDO_MEMBER` (and `$HYDO_MEMBER_ADDR`, `$HYDO_GROUP`). It may
    /// run while the member is down. `hydo explore --cluster-faults` draws such removals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove: Option<Text>,
    /// The system's own command that adds a removed member again (Milestone 401):
    /// `J=<member>@<at>+<back>` runs it before step at+back, with the same variables as
    /// `remove:`. Without it a removed member comes back only as the system brings it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

choice!(
    /// How a group's killed members are started again.
    GroupRestart { OneByOne = "one-by-one", Together = "together" }
);

choice!(
    /// Which links between a group's members the explorer draws network faults on.
    GroupLinks { DependsOn = "depends_on", All = "all" }
);

/// A fake outside service (HTTP, or cleartext HTTP/2 gRPC).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Fake {
    pub name: Text,
    pub port: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "http"))]
    pub protocol: Option<Param<FakeProtocol>>,
    /// Where a request's idempotency key is (an extractor such as header:Idempotency-Key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency: Option<Text>,
    /// Where a request's reference is (an extractor such as json:order).
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<Vec<FakeRoute>>,
    /// HTTPS: the fake also answers TLS for these host names, with a certificate of the image's
    /// own test CA, which the guest and every image service trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// HTTPS for a fake or a proxy (MANIFEST.md "HTTPS for fakes and proxies").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Tls {
    /// The host names the system calls (e.g. api.stripe.com); /etc/hosts sends them here.
    pub hosts: Vec<String>,
    /// The TLS port on the endpoint's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 443))]
    pub port: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct FakeRoute {
    pub name: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<Text>,
    /// The HTTP status of the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<i64>,
    /// The gRPC status code of the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Text>>,
    /// The answer body (a template).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Text>,
    /// gRPC: the answer message's protobuf bytes in hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Text>,
    /// The route has an effect in the outside world (a charge, an email).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<bool>,
    /// The same idempotency key again gets the first answer and no new effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook: Option<Webhook>,
    /// Store fields of the object a request creates or changes, when it takes effect; later
    /// answers read them as `{obj:<field>}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<FakeSave>,
    /// The key (a template) of the object a request is about; a missing one is answered 404 and
    /// takes no effect. The answer reads its fields as `{obj:<field>}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<Text>,
    /// The answer bodies of an `H=` rule `status=<code>` on this route (templates), by status
    /// (`'404'`), class (`'5XX'`) or `default`; without one, hydo's own error body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<IndexMap<String, Text>>,
    /// The route takes only a request that has this header, whatever its value (Milestone
    /// 329): `If-None-Match` or `If-Match` makes a route of an S3 client's conditional writes.
    /// A request without it goes on to the next route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_header: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// `save:` of a fake's route: the object's key and the fields to store (templates).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct FakeSave {
    pub key: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<IndexMap<String, Text>>,
}

/// `sign:` of a webhook: an HMAC-SHA256 signature header on every delivery attempt.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct WebhookSign {
    /// The header that carries the signature.
    pub header: Text,
    /// The endpoint secret; its bytes are the HMAC key.
    pub secret: Text,
    /// What is signed: `{ts}` (the attempt's Unix seconds), `{body}` and the webhook's values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "{ts}.{body}"))]
    pub payload: Option<Text>,
    /// The header's value; `{hmac}` is the signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "t={ts},v1={hmac}"))]
    pub value: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "hex"))]
    pub encoding: Option<SignEncoding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SignEncoding {
    Hex,
    Base64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Webhook {
    /// http://<address>:<port>/<path> of the system.
    pub url: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Text>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign: Option<WebhookSign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A fault proxy in front of a real service.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Proxy {
    pub name: Text,
    pub port: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "http"))]
    pub protocol: Option<Param<ProxyProtocol>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency: Option<Text>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<Vec<ProxyRoute>>,
    /// <address>:<port> of the real service (or give service:).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Text>,
    /// The service (with a port:) the proxy stands in front of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<Text>,
    /// HTTPS: the proxy also answers TLS for these host names (and forwards in plain text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ProxyRoute {
    pub name: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<Text>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<bool>,
    /// http proxies (Milestone 242): a repeat of an idempotency key that took effect gets the
    /// service's first answer and does not reach the service, as a provider that keeps
    /// idempotency keys answers; needs the proxy's idempotency:.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotent: Option<bool>,
    /// http proxies (Milestone 329): the answer bodies of an `H=` rule `status=<code>` on this
    /// route (templates), by status (`'412'`), class (`'5XX'`) or `default`; without one,
    /// hydo's own error body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<IndexMap<String, Text>>,
    /// The route takes only a request that has this header, whatever its value (Milestone
    /// 329): `If-None-Match` or `If-Match` makes a route of an S3 client's conditional writes.
    /// A request without it goes on to the next route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_header: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A ready-made emulator of an outside service (Milestone 242): `use:` names the catalog entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Emulator {
    /// The catalog entry: stripe (stripe-mock behind HTTPS for api.stripe.com), smtp (Mailpit),
    /// s3 (rclone's S3 server).
    #[serde(rename = "use")]
    pub uses: Param<EmulatorKind>,
    /// [a-z][a-z0-9_]*: the proxy's name, which H= tokens and the record's checks use (default:
    /// the use: value). The emulator's service is <name>_emulator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<Text>,
    /// The port the system calls (the proxy's plain listener; default: stripe 12111, smtp 1025,
    /// s3 9000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    /// Where a request's business reference is (an extractor such as form:metadata[order]),
    /// for the record and its checks.
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Text>,
    /// stripe: HTTPS for api.stripe.com with the image's test CA (default true); false leaves
    /// only the plain port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub tls: Option<bool>,
    /// s3: buckets that exist from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buckets: Option<Vec<Text>>,
    /// s3: true makes every write that the emulator acknowledged survive a power cut of the guest
    /// (Milestone 354; default false). The data folder and its buckets get ext4's attribute S
    /// (chattr +S), so each write and each change of a folder reaches the disk before rclone
    /// answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub durable: Option<bool>,
    /// The emulator's service's address (Milestone 316). With network: bridge the default is
    /// the first free one of 10.89.1.1, 10.89.1.2, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// The `browser:` section (Milestone 253): a team's Playwright project, run unchanged as the
/// workload, and what hydo watches in its pages.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Browser {
    /// The folder of the Playwright project, relative to the manifest: its playwright.config,
    /// its tests and its node_modules (run `npm ci` there first: the guest has no network). It is
    /// copied to /opt/hydo/web/tests. Required unless `explore` is given.
    #[serde(default)]
    pub tests: Text,
    /// A walk through the pages that hydo makes itself, instead of tests (Milestone 258): the
    /// workload is a seeded walk, named by the schedule token I=.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explore: Option<BrowserExplore>,
    /// The version of @playwright/test in the tests' node_modules; hydo pins the Playwright
    /// image of that version (default and only pinned version: 1.65.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playwright: Option<Text>,
    /// The browser's service name (default browser); the invariants are <name>.<property>.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<Text>,
    /// The browser's address on the bridge (default 10.89.0.250).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<Text>,
    /// Workload steps (default 1): step i runs shard i+1 of `playwright test --shard`, so that
    /// faults can be placed between test files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 1))]
    pub shards: Option<i64>,
    /// More arguments for `playwright test`, such as --project=chromium or --grep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<Text>>,
    /// Variables for the tests and the web server their config starts (the base URL of the API,
    /// the folder of the built app).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, Scalar>>,
    /// Every test must pass (default true). Under faults the tests' own assertions often fail by
    /// design; false keeps only the watched properties.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub must_pass: Option<bool>,
    /// Seconds per workload call (default 600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 600))]
    pub timeout: Option<i64>,
    /// What hydo watches in every page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<BrowserWatch>,
    /// Which pages get a screenshot (default failures: a page that ends its test with a busy or
    /// error element; all: every page at the end of its test; compare: all, and each compared
    /// with the file of the same name in `screens_ref`, pixel for pixel, as the invariant
    /// <name>.screens_match). The screenshots go to the run directory's screens/.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "failures"))]
    pub screens: Option<Param<BrowserScreens>>,
    /// The folder of the reference screenshots for `screens: compare`, relative to the manifest
    /// (default hydo-screens): a passing run's screens/*.png. It is copied to
    /// /opt/hydo/web/screens-ref.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screens_ref: Option<Text>,
    /// Milestone 334, with `explore` only: the check <name>.acked_shown, that the pages show
    /// every object whose id the server acknowledged in a write. true takes the defaults: every
    /// object that a POST or PUT returned an id of, on the walk's start page, as a link whose
    /// path ends with /<kind>/<id> (the kind is the last word of the write's path). It runs at
    /// the end of the run and in the recovery boot after a power cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_back: Option<BrowserReadBack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// `browser.read_back` (Milestone 334): true, false, or which acknowledged objects the pages must
/// show, where and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "true, false, or a mapping with objects:, setup: and wait_ms:"
)]
pub enum BrowserReadBack {
    On(bool),
    Spec(BrowserReadBackSpec),
}

/// The mapping of `browser.read_back`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserReadBackSpec {
    /// The kinds of objects to look for (default one entry of the defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objects: Option<Vec<BrowserReadBackObject>>,
    /// The steps that sign in when the check's browser has no session of the walk, as in the
    /// recovery boot after a power cut (default the walk's own setup).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Vec<BrowserSetupStep>>,
    /// How long a page may take to show its objects, in milliseconds (default 10000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 10000))]
    pub wait_ms: Option<i64>,
}

/// One kind of object of `browser.read_back.objects`. {id} in page, shows and unless is the id
/// that the write's answer returned, and {<group>} a named group of writes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserReadBackObject {
    /// A regular expression over `<METHOD> <path>` of an acknowledged write whose answer
    /// returned an id (default `^(POST|PUT) `), such as
    /// `^POST /api/projects/(?<project>\d+)/tasks$`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writes: Option<Text>,
    /// The object's name in the check's sentences, such as task (default the last word of the
    /// write's path, in the singular).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<Text>,
    /// The path of the page that lists such an object, such as /orders/{id} (default the walk's
    /// start page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Text>,
    /// A Playwright selector of what shows the object on that page, such as
    /// `a[href$="/tasks/{id}"]` or `text=Order {id}` (default a link whose path ends with
    /// /<kind>/<id>).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<Text>,
    /// A regular expression over `<METHOD> <path>` of a later acknowledged write that removes
    /// the object on purpose (default `^DELETE <any path>/<kind>/{id}$`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless: Option<Text>,
}

/// `browser.explore` (Milestone 258): hydo walks through the app's pages itself. Each workload
/// step is one part of the walk, in a fresh browser that keeps the cookies and the page of the
/// part before; each action is drawn from the schedule's I= seed and the page's accessibility
/// tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserExplore {
    /// The URL the walk starts on, as the browser in the guest reaches the app
    /// (http://<a service's address or localhost>:<port>/<path>).
    pub start: Text,
    /// A command line that starts the app's web server in the browser's service before each
    /// step, as Playwright's webServer does (default none: a service serves the app).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Text>,
    /// Workload steps (default 4, at least 4): a fault can fall between two parts of the walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 4))]
    pub steps: Option<i64>,
    /// Actions in each step (default 10); I=<seed>,n<k> takes k.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 10))]
    pub actions: Option<i64>,
    /// Steps before the walk, such as signing in: each one of open, click (with role), fill
    /// (with with), press, see, wait. They run in the first step without a saved session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Vec<BrowserSetupStep>>,
    /// Regular expressions of control names the walk never uses (default: log out, sign out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avoid: Option<Vec<Text>>,
    /// The walk follows only links under this path prefix (default /).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<Text>,
    /// More texts the walk types into text fields, besides hydo's own edge values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Text>>,
    /// The wait after each action, in milliseconds (default 700).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 700))]
    pub settle_ms: Option<i64>,
    /// The wait at the end of each step, before the browser closes, in milliseconds (default
    /// 3000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 3000))]
    pub quiet_ms: Option<i64>,
    /// Milestone 390: steps that sign in again, as `setup`'s, when a page of the walk is the
    /// sign-in page (its path matches `signed_out`), at a step's start or after an action. A
    /// session can end during a walk, and without them the walk stays on the sign-in page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<Vec<BrowserSetupStep>>,
    /// Milestone 390: a regular expression, case-insensitive, over the path of the sign-in page
    /// (default `(^|/)(login|log-in|signin|sign-in|sign_in)(/|$)`); only with `sign_in`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_out: Option<Text>,
    /// Milestone 390: drag and drop between lists, such as Kanban cards between buckets: each
    /// entry names the items that can be dragged and the places they can be dropped on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<Vec<BrowserDrag>>,
    /// Milestone 396: the check <name>.reload_same. After an action, a second page of the same
    /// account loads the page again, and the texts of the two pages' main regions and their links
    /// to the objects the walk made must be the same. true checks after a quarter of the actions,
    /// drawn from the walk's seed; all after every action; a number is the share in percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_check: Option<BrowserReloadCheck>,
    /// Milestone 396: the time zone and the locale of the walk's browser (default UTC and
    /// en-US).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<BrowserZone>,
    /// Milestone 396: a second account, whose walk runs beside the first one's in a browser of
    /// its own, its actions interleaved with the first one's by the walk's seed. It adds the checks
    /// <name>.no_leak, <name>.changes_reach and <name>.no_lost_update; with twin, the second
    /// browser repeats the first one's actions in its own zone, and <name>.zones_agree replaces
    /// the last two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<BrowserSecond>,
    /// Milestone 399: small (the default) keeps the filmstrip's small frames only; full also keeps
    /// a frame of 1920 by 1080 pixels after every action and every setup step, with the box and
    /// the click point of the element it acted on and the page's scroll position, for `hydo
    /// report --video`. The frames cost the walk guest time, so its timing differs from the walk
    /// without them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "small"))]
    pub film: Option<Text>,
    /// Milestone 399: the pages that a pass in the recovery boot of a failed run opens after the
    /// checks, signed in with `sign_in`, each saved as a full-size frame with the boxes of the
    /// watched error elements and of the texts it names; only with `film: full`. Without an entry
    /// that fits, the pass opens the paths that the failing check's output names, else `start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Vec<BrowserShow>>,
}

/// One entry of `browser.explore.show` (Milestone 399).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserShow {
    /// A path of the app, such as /hydo/demo. An entry without a page names texts that every
    /// frame after a restart boxes, in the read-back check and in the pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Text>,
    /// A regular expression over the id of the failing check; the entry is opened only when it
    /// matches (default: for any failing check).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Text>,
    /// Texts whose elements the frame boxes, such as an error message that proves the failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Vec<Text>>,
}

/// `browser.explore.reload_check` (Milestone 396): true, false, all, a share in percent, or a
/// mapping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "true, false, all, a share in percent (1 to 100), or a mapping with share:, region: and ignore:"
)]
pub enum BrowserReloadCheck {
    On(bool),
    Share(i64),
    All(Text),
    Spec(BrowserReloadSpec),
}

/// The mapping of `browser.explore.reload_check`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserReloadSpec {
    /// The share of the actions after which the page is loaded again, in percent, or all
    /// (default 25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<Scalar>,
    /// A CSS selector of the part of the page that is compared (default the page's main, else
    /// its body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<Text>,
    /// CSS selectors of parts that the comparison leaves out, besides overlays, toasts, busy
    /// elements and form fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignore: Option<Vec<Text>>,
}

/// A browser's time zone and locale (Milestone 396), which Playwright sets for its context.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserZone {
    /// An IANA time zone, such as America/New_York (default UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<Text>,
    /// A language tag, such as de-DE (default en-US).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<Text>,
}

/// `browser.explore.second` (Milestone 396): the second account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserSecond {
    /// The steps that make the second account or sign it in, as `setup`'s; they run in the
    /// first step, after the first account's setup. [] for an app without accounts.
    pub setup: Vec<BrowserSetupStep>,
    /// Steps that sign the second account in again, as `sign_in`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<Vec<BrowserSetupStep>>,
    /// The time zone and the locale of the second account's browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<BrowserZone>,
    /// The first account's steps that share an object with the second account, once, after both
    /// made their accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<Vec<BrowserSetupStep>>,
    /// A regular expression over `<METHOD> <path>` of the writes that share the object of their
    /// path with the second account (default a PUT, POST or PATCH whose path ends in share,
    /// users, members, teams, collaborators, permissions or invites). An object made inside a
    /// shared one is shared too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares: Option<Text>,
    /// The second browser repeats each action of the first one in its own zone, and the check
    /// <name>.zones_agree compares the dates and times both saved (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twin: Option<bool>,
}

/// One entry of `browser.explore.drag` (Milestone 390): CSS selectors of what the walk can drag
/// and of where it can drop it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserDrag {
    /// The items that can be dragged, such as `.kanban-card`. An item is chosen by its text.
    pub items: Text,
    /// The places an item can be dropped on, such as `.bucket .tasks`. A place is chosen by its
    /// place among them; the one that holds the item is left out.
    pub into: Text,
}

/// One step of `browser.explore.setup`: one of open, click, fill, press, see or wait.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserSetupStep {
    /// Open this path (or URL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Text>,
    /// Click the button or link of this accessible name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click: Option<Text>,
    /// The ARIA role of the control that click names (default: a button or a link).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Text>,
    /// Fill the field of this label or placeholder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Text>,
    /// Milestone 396: type into the field of this label or placeholder key by key, for a search
    /// field that answers keys and not a fill.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<Text>,
    /// Milestone 396: choose, in the list of this label, the option whose label is `with`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<Text>,
    /// What fill or type types, or the option that select chooses.
    #[serde(rename = "with", default, skip_serializing_if = "Option::is_none")]
    pub with: Option<Scalar>,
    /// Press this key, such as Enter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<Text>,
    /// Wait until this text is on the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub see: Option<Text>,
    /// Wait this many milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<i64>,
}

/// What hydo watches in the pages of `browser:` (Milestone 253). An empty list turns its
/// invariant off.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct BrowserWatch {
    /// Uncaught exceptions and unhandled promise rejections are findings (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub errors: Option<bool>,
    /// console.error calls count as errors too (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = true))]
    pub console: Option<bool>,
    /// CSS selectors of busy elements: spinners, progress bars (default [aria-busy=true] and
    /// [role=progressbar]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<Vec<Text>>,
    /// How long a busy element may stay, in milliseconds (default 10000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 10000))]
    pub busy_max_ms: Option<i64>,
    /// CSS selectors of error elements: toasts, chips, banners (default [role=alert] and
    /// [role=alertdialog]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alerts: Option<Vec<Text>>,
    /// How soon after a failed request an error element must show, unless the page sends the
    /// request again, in milliseconds (default 5000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 5000))]
    pub failures_within_ms: Option<i64>,
    /// Only the pages' fetch and XHR requests under this path prefix are judged (default all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<Text>,
    /// A regular expression over a request's path: only a failed request that matches must be
    /// shown (default every judged request), for example the writes of an API whose reads run in
    /// the background (Milestone 258). It also matches `<METHOD> <path>`, such as
    /// `^(POST|PATCH|DELETE) /api/` for an API whose reads and writes share a path
    /// (Milestone 273).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failures_of: Option<Text>,
    /// Texts no page may print (default NaN, undefined, [object Object], Invalid Date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Vec<Text>>,
    /// The requests whose answers a page must show up to date (Milestone 393): true for every GET
    /// request under `requests`, or a regular expression over a request's `<METHOD> <path>`. When
    /// an answer comes after the answer of a newer request of the same method and path, the page
    /// must show the newer one (the property `<browser>.newest_answer_shown`). Default off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<BrowserAnswers>,
}

/// `browser.watch.answers` (Milestone 393): true, false, or a regular expression over a
/// request's `<METHOD> <path>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "true, false, or a regular expression over a request's <METHOD> <path>"
)]
pub enum BrowserAnswers {
    On(bool),
    Matching(Text),
}

/// Error logs as findings: true (every default), false (off), or a mapping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "true, false, or a mapping (level, max, services)"
)]
pub enum ErrorsSetting {
    On(bool),
    Config(ErrorsConfig),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ErrorsConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "error"))]
    pub level: Option<Param<ErrorLevel>>,
    /// The most error kinds one boot prints, 1..200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 40))]
    pub max: Option<i64>,
    /// The services whose logs are scanned (default: every service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct ServiceErrors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "auto"))]
    pub format: Option<Param<ErrorFormat>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Param<ErrorLevel>>,
    /// Also an error line (POSIX ERE).
    #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
    pub match_: Option<String>,
    /// Never an error line (POSIX ERE).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignore: Option<String>,
    /// More log files the service writes (absolute paths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    /// More parts to blank out of the template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<Vec<Normalize>>,
    /// true: not this service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A regular expression (replaced by *), or {pattern, replace}.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a regular expression (replaced by *), or {pattern, replace}"
)]
pub enum Normalize {
    Pattern(String),
    Rule(NormalizeRule),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct NormalizeRule {
    pub pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// The test composer's plan: small commands composed into seeded rounds (the schedule token W=),
/// properties, and saved regressions. The hydo/ folder fills commands, checks and regressions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct Test {
    /// At most this many commands at once (1..16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 4))]
    pub parallel: Option<i64>,
    /// Parallel drivers started per round (1..8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 2))]
    pub per_round: Option<i64>,
    /// A round every this many ms of guest time (10..60000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 200))]
    pub round_ms: Option<i64>,
    /// Seconds per command (1..3600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 60))]
    pub command_timeout: Option<i64>,
    /// After the last round, running commands get this long (1..3600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 60))]
    pub drain_timeout: Option<i64>,
    /// Default period of always checks (1..3600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 2))]
    pub check_every: Option<i64>,
    /// Default deadline of eventually checks (1..3600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 30))]
    pub check_within: Option<i64>,
    /// 0 = no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 0))]
    pub max_commands: Option<i64>,
    /// 0 = none; else no command starts later than this after round 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = 0))]
    pub budget_ms: Option<i64>,
    /// true: what the first commands write to $HYDO_ACKED and $HYDO_OUTCOMES during
    /// provisioning stays in those files for the run, so operations made in the seed are among
    /// the client's records (default false: the run's files start empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = false))]
    pub first_records: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<TestCommand>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Vec<TestCheck>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regressions: Option<Vec<TestRegression>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A composed command; its id is <kind>_<name>.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct TestCommand {
    /// Letters, digits, '.', '_', '-'.
    pub name: Text,
    pub kind: Param<CommandKind>,
    pub run: CommandLine,
    /// Seconds (default: test.command_timeout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<i64>,
    /// 8 to 64 lowercase hex digits: a hash of the command's code (an SDK computes it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
}

/// A composed check; its name is its property id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct TestCheck {
    pub name: Text,
    pub kind: Param<TestCheckKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<CommandLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<Text>,
    /// kind always: seconds between checks (default test.check_every).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<i64>,
    /// kind eventually: the deadline (default test.check_within).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Param<Anchor>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
    /// Retired (a history check written here; top-level checks: is its home).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("deprecated" = true))]
    pub history: Option<Text>,
    /// Retired (a history check written here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("deprecated" = true))]
    pub model: Option<Text>,
    /// Retired (a history check written here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("deprecated" = true))]
    pub initial: Option<Text>,
    /// Retired (a history check written here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("deprecated" = true))]
    pub consistency: Option<Text>,
}

/// A saved schedule replayed by `hydo repro --regressions`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, expecting = "a mapping")]
pub struct TestRegression {
    /// Default r<index>.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<Text>,
    /// '<host tokens> | run <guest tokens>'.
    pub schedule: String,
    /// ok (default), violation, or fp=<16 hex digits>.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<Text>,
    /// The command ids at save time (seed-form W= regressions written before M98).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<Text>>,
    /// The resolved composition a W=@<key> names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose: Option<Text>,
    /// Command id -> content hash at save time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<IndexMap<String, Text>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_schedule: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Scalar>,
    /// The build parameters the regression needs, name -> value (a file's `# params: k=v`;
    /// added in Milestone 355). `hydo repro --regressions` runs it only on an image built with
    /// these values, and says which image to build otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<IndexMap<String, Text>>,
}

// ------------------------------------------------------------------ reading

/// The format of a document (its `format:`; a document without one is format 1), or a refusal
/// that names the format the document needs. `have` is this hydo's version, for the message.
pub fn check_format(doc: &Value, have: Option<&str>) -> Result<u64, ManifestError> {
    let Some(f) = doc.as_object().and_then(|o| o.get("format")) else {
        return Ok(FORMAT);
    };
    let this = match have {
        Some(v) => format!("this hydo ({v})"),
        None => "this hydo".to_string(),
    };
    match f.as_u64() {
        Some(n) if n == FORMAT => Ok(n),
        Some(n) if n > FORMAT => {
            let pin = doc
                .get("hydo_version")
                .filter(|v| truthy(v))
                .map(|v| format!("; the file asks for hydo_version {}", crate::py::str_of(v)))
                .unwrap_or_default();
            Err(err(format!(
                "format: this file is written in project format {n}, and {this} reads project format {FORMAT} only; install a newer hydo, one that reads format {n}{pin}"
            )))
        }
        _ => Err(err(format!(
            "format: the project format, a whole number; {this} reads format {FORMAT} (got {})",
            repr(f)
        ))),
    }
}

/// The document read into the model: its keys, nesting and kinds of value (not the value rules,
/// which the validator checks). The message names the place: `services[0].mounts[1]: ...`.
pub fn from_value(doc: &Value) -> Result<Project, ManifestError> {
    serde_path_to_error::deserialize::<_, Project>(doc).map_err(|e| {
        let path = e.path().to_string();
        let wh = if path == "." || path.is_empty() {
            "top level".to_string()
        } else {
            path
        };
        err(format!(
            "{wh}: {} (project format {FORMAT}; the schema is {SCHEMA_PATH})",
            plain_words(&e.inner().to_string())
        ))
    })
}

/// serde's words for kinds of value, in the manifest's words.
fn plain_words(m: &str) -> String {
    let mut s = m.to_string();
    for (from, to) in [
        ("expected i64", "expected a whole number"),
        ("expected u64", "expected a whole number"),
        ("expected a sequence", "expected a list"),
        ("invalid type: sequence", "invalid type: list"),
        ("expected a boolean", "expected true or false"),
    ] {
        s = s.replace(from, to);
    }
    static MAP: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re =
        MAP.get_or_init(|| regex::Regex::new(r"\b(invalid type: map|expected a map)\b").unwrap());
    re.replace_all(&s, "${1}ping").into_owned()
}

/// The model as canonical JSON (keys in the model's order, absent keys left out).
pub fn to_json(p: &Project) -> Value {
    serde_json::to_value(p).unwrap_or(Value::Null)
}

/// The JSON Schema of the format, generated from the types.
pub fn schema() -> Value {
    let g = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let s = g.into_root_schema_for::<Project>();
    let mut v = serde_json::to_value(&s).unwrap_or(Value::Null);
    if let Value::Object(o) = &mut v {
        o.insert(
            "$comment".into(),
            Value::String(format!(
                "Generated from hydo-manifest's model (hydo/crates/hydo-manifest/src/model.rs); do not edit. Project format {FORMAT}, experimental until hydo 1.0: within format {FORMAT} keys are only added. HYDO_BLESS=1 cargo test -p hydo-manifest --test format rewrites it."
            )),
        );
    }
    v
}

/// The schema as the committed file holds it.
pub fn schema_text() -> String {
    serde_json::to_string_pretty(&schema()).unwrap_or_default() + "\n"
}
