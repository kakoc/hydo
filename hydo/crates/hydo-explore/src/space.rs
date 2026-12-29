//! The fault space of an onboarded project (the port of hydo/explore/manifest_space.py).
//!
//! For `--manifest <hydo.yaml>` (or an `explore-ob-*` image, whose manifest is read from the image
//! itself) the explorer draws faults from the project's services, ports, links, steps and knobs
//! instead of the four-service stack's fixed names ([`Space::apply`]), and every schedule is
//! filtered by [`Space::restrict`] before it is printed: fault kinds the manifest's `faults:` list
//! leaves out are dropped (a lying disk falls back to a plain power cut when only `cut` is allowed),
//! and so are network faults on services without a port. The draws are unchanged, so a manifest
//! with the stack's names and step count gives the stack explorer's schedules.

use crate::gen::Ex;
use crate::sched::{Pause, KV, S};
use hydo_manifest::py::{int_of, str_of, truthy};
use serde_json::{json, Map, Value};
use std::path::Path;

/// The name a timed pause gives the workload's own process tree (Milestone 216).
pub const WORKLOAD: &str = "workload";

/// Whether a pause target is the workload: its process tree (Milestone 216) or threads of it,
/// `workload/<name>[#<k>]` (Milestone 226).
pub fn is_workload(t: &str) -> bool {
    t == WORKLOAD || t.strip_prefix(WORKLOAD).is_some_and(|r| r.starts_with('/'))
}
pub const FAULT_KINDS: [&str; 7] = ["kill", "pause", "network", "oneway", "cut", "clock", "disk"];
/// Guest tokens with a fixed meaning; a manifest knob may not reuse one.
pub const RESERVED_TOKENS: [&str; 17] = [
    "K", "P", "N", "O", "C", "T", "Q", "X", "B", "F", "H", "W", "A", "G", "L", "U", "I",
];
pub const PF_REQ_KINDS: [&str; 4] = ["status", "delay", "drop", "reset"];
pub const PF_HOOK_KINDS: [&str; 4] = ["dup", "reorder", "late", "lost"];
pub const PF_TCP_KINDS: [&str; 3] = ["delay", "drop", "reset"];

/// The options of `hydo explore` that draw fault kinds of their own, for the line
/// [`Space::plain_with`] prints (Milestone 301).
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub new_faults: bool,
    /// [`Drawn::new_faults`] is the default of the image's fingerprint epoch, not an option
    /// (Milestone 530, tentative number): the line names `--no-new-faults`.
    pub new_faults_default: bool,
    pub strategy: String,
    /// `--protocol-faults` or `--protocol-cover`: `H=` on the fakes and proxies.
    pub protocol: bool,
    /// `--grpc-faults`.
    pub grpc: bool,
    /// `--storage-faults`: `G=` and `L=`.
    pub storage: bool,
    /// `--cluster-faults`: kills, pauses and partitions of the groups.
    pub cluster: bool,
    /// `--pause-workload`.
    pub workload_pauses: bool,
    /// `--pause-thread`.
    pub thread_pauses: bool,
    /// `--upgrades`.
    pub upgrades: bool,
    /// `--block-faults` (Milestone 313).
    pub block: bool,
    /// `--service-clocks` (Milestone 375).
    pub service_clocks: bool,
    /// `--answer-faults` (Milestone 393).
    pub answer_faults: bool,
    /// `--link-cuts` (Milestone 393).
    pub link_cuts: bool,
    /// `--setup-faults` (Milestone 401).
    pub setup_faults: bool,
    /// `--reactive-at` (Milestone 345): each schedule is one aimed reaction, and nothing is drawn.
    pub aimed: bool,
}

/// A group of the manifest's `groups:` (Milestone 195): its members in order, whether it has a
/// `primary:` probe, and whether every member has `addr:` (its links can be cut).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceGroup {
    pub name: String,
    pub members: Vec<String>,
    pub primary: bool,
    pub linked: bool,
    /// Milestone 401: the group names the system's commands that remove a member (`remove:`)
    /// and add it again (`add:`), so `J=` can change its members.
    pub remove: bool,
    pub add: bool,
}

/// An H= target: a fake's route, a proxy, or a proxy's route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PfTarget {
    pub name: String,
    pub req: Vec<String>,
    pub hook: Vec<String>,
    pub proto: String,
    /// The error statuses a fake's route or an http proxy's route declares in `errors:`
    /// (Milestones 249 and 329), which a drawn `status=` takes besides hydo's own four; empty
    /// for every other target.
    pub statuses: Vec<i64>,
}

#[derive(Clone, Debug)]
pub struct Space {
    /// The validated manifest data (as hydo-build holds it).
    pub m: Value,
    pub name: String,
    /// The test composer's plan meta, when the manifest has a plan.
    pub compose: Option<Value>,
    pub svcs: Vec<String>,
    pub ported: Vec<String>,
    pub links: Vec<String>,
    pub fc_pairs: Vec<(String, String)>,
    pub pf_targets: Vec<PfTarget>,
    pub steps: i64,
    pub faults: Vec<String>,
    /// (token, safe value, relaxed values)
    pub knobs: Vec<(String, String, Vec<String>)>,
    /// The services with `storage:` (G=), and those with their own file system (L=).
    pub storage_svcs: Vec<String>,
    pub own_fs_svcs: Vec<String>,
    /// `groups:` (M195), and the services with `addr:` (a partition's ends).
    pub groups: Vec<SpaceGroup>,
    pub addr_svcs: Vec<String>,
    /// `workload.kind: test` (M205): a test program, often run once. The generators then draw
    /// as for 4 steps and every fault's step is folded into the workload's own steps; no fault
    /// kind is drawn unless `faults:` lists it; a failure is in the class `test-failed`.
    pub test: bool,
    /// The services with `job: true` (Milestone 225): one-shot jobs, never a fault target, so
    /// they are left out of every list above.
    pub jobs: Vec<String>,
    /// `clock_points:` (Milestone 225): the times a clock fault may step the clock to.
    pub clock_points: Vec<String>,
    /// `services[].versions` (Milestone 238): each service with versions, in the manifest's
    /// order, as (service, its own version, its other versions).
    pub versions: Vec<(String, String, Vec<String>)>,
    /// The same as written, before `{{param}}` references are replaced.
    pub versions_raw: Vec<(String, String, Vec<String>)>,
    /// The services with `clock: own` (Milestones 372 and 375), in the manifest's order: the
    /// targets of `--service-clocks`'s `T=<svc>@<at>:<change>`.
    pub clock_svcs: Vec<String>,
    /// The fault kinds `hydo explore --without` leaves out (Milestone 400), in the order given:
    /// they are gone from [`Space::faults`] too, and [`Space::restrict`] drops what only this
    /// list can say (the storage kinds of a manifest without `faults:`, `H=` of `protocol`).
    pub without: Vec<String>,
}

/// `{{name}}` in the version names replaced by the image's parameter values (`params`), else by
/// the manifest's defaults (`params:`).
fn resolve_versions(
    raw: &[(String, String, Vec<String>)],
    m: &Value,
    params: &[(String, String)],
) -> Vec<(String, String, Vec<String>)> {
    let value = |k: &str| -> Option<String> {
        params
            .iter()
            .rev()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
            .or_else(|| m.get("params").and_then(|p| p.get(k)).map(str_of))
    };
    let sub = |t: &str| -> String {
        let mut out = String::new();
        let mut rest = t;
        while let Some(i) = rest.find("{{") {
            out.push_str(&rest[..i]);
            match rest[i + 2..].find("}}") {
                Some(j) => {
                    let k = &rest[i + 2..i + 2 + j];
                    match value(k) {
                        Some(v) => out.push_str(&v),
                        None => out.push_str(&rest[i..i + 4 + j]),
                    }
                    rest = &rest[i + 4 + j..];
                }
                None => {
                    out.push_str(&rest[i..]);
                    rest = "";
                }
            }
        }
        out.push_str(rest);
        out
    };
    raw.iter()
        .map(|(s, v, o)| (s.clone(), sub(v), o.iter().map(|x| sub(x)).collect()))
        .collect()
}

fn arr(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    }
}

fn get<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).filter(|x| !x.is_null())
}

/// Python `str()` of a scalar read from the manifest.
fn pstr(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(_) => crate::py::py_str(v),
        _ => str_of(v),
    }
}

/// A fault kind of `faults:` in words, for the first line of an exploration.
pub fn kind_words(k: &str) -> &'static str {
    match k {
        "kill" => "crashes",
        "network" => "network faults",
        "cut" => "power cuts",
        "disk" => "disk faults",
        "pause" => "pauses",
        "clock" => "clock jumps",
        "oneway" => "one-way network faults",
        "freeze" => "freezes at a packet",
        "protocol" => "faults of the outside services",
        "corrupt" => "corrupted files",
        "powerloss" => "one service's power losses",
        "term" => "graceful stops",
        _ => "",
    }
}

impl Space {
    /// manifest_space.Space(text...) after hydo-manifest's reading: `m` validated, `compose` the
    /// plan meta (None without a plan).
    pub fn new(m: Value, compose: Option<Value>) -> Result<Space, String> {
        let name_of = |s: &Value| str_of(s.get("name").unwrap_or(&Value::Null));
        // a one-shot job (`job: true`) runs before its dependents and then only idles: no fault
        // is drawn on it
        let is_job = |s: &Value| s.get("job") == Some(&Value::Bool(true));
        let all_services = arr(m.get("services"));
        let jobs: Vec<String> = all_services
            .iter()
            .filter(|s| is_job(s))
            .map(name_of)
            .collect();
        // an emulator's service (`emulators:`, Milestone 242) stands for the outside world: its
        // faults are H= tokens on its proxy, so no other fault is drawn on it either
        // and so does the browser of `browser:` (Milestone 253): it only idles; the tests run in
        // it from the workload
        let mut emulators = hydo_manifest::emulators::services(&m);
        emulators.extend(hydo_manifest::browser::services(&m));
        let services: Vec<Value> = all_services
            .into_iter()
            .filter(|s| !is_job(s) && !emulators.contains(&name_of(s)))
            .collect();
        let clock_points: Vec<String> = arr(m.get("clock_points")).iter().map(str_of).collect();
        let svcs: Vec<String> = services.iter().map(name_of).collect();
        let clock_svcs: Vec<String> = services
            .iter()
            .filter(|s| s.get("clock").and_then(Value::as_str) == Some("own"))
            .map(name_of)
            .collect();
        let ported: Vec<String> = services
            .iter()
            .filter(|s| get(s, "port").is_some_and(truthy))
            .map(name_of)
            .collect();
        let addr: Vec<String> = services
            .iter()
            .filter(|s| get(s, "addr").is_some_and(truthy))
            .map(name_of)
            .collect();
        let groups: Vec<SpaceGroup> = arr(m.get("groups"))
            .iter()
            .map(|g| {
                let members: Vec<String> = arr(g.get("services")).iter().map(str_of).collect();
                SpaceGroup {
                    name: str_of(g.get("name").unwrap_or(&Value::Null)),
                    linked: members.iter().all(|s| addr.contains(s)),
                    primary: get(g, "primary").is_some_and(truthy),
                    remove: get(g, "remove").is_some_and(truthy),
                    add: get(g, "add").is_some_and(truthy),
                    members,
                }
            })
            .collect();
        let addr_svcs = addr.clone();
        let mut links: Vec<String> = Vec::new();
        if addr.len() >= 2 {
            for (i, a) in addr.iter().enumerate() {
                for b in &addr[i + 1..] {
                    links.push(format!("{a}-{b}"));
                }
            }
            if addr.len() > 2 {
                links.extend(addr.iter().map(|a| format!("{a}-*")));
            }
        }
        if m.get("network").and_then(Value::as_str) == Some("bridge") {
            // Milestone 374: the members of a group with `links: all` talk to each other
            let meshes: Vec<Vec<String>> = arr(m.get("groups"))
                .iter()
                .filter(|g| get(g, "links").and_then(Value::as_str) == Some("all"))
                .map(|g| arr(g.get("services")).iter().map(str_of).collect())
                .collect();
            links = bridge_links(&services, &meshes);
        }
        let fc_pairs = fc_pairs(&services);
        let pf_targets = pf_targets(&m);
        let steps = m
            .get("workload")
            .and_then(|w| w.get("steps"))
            .and_then(int_of)
            .unwrap_or(0) as i64;
        let test = m
            .get("workload")
            .and_then(|w| w.get("kind"))
            .and_then(Value::as_str)
            == Some("test");
        if steps < 4 && !(test && steps >= 1) {
            return Err(format!(
                "manifest_space: workload.steps={steps}; the generators need at least 4 steps \
                 (a workload that runs a test program takes fewer with workload.kind: test)"
            ));
        }
        let faults: Vec<String> = match m.get("faults") {
            Some(v) if truthy(v) => arr(Some(v)).iter().map(str_of).collect(),
            // a test program: only the timing streams the options add (--timing, --turns, ...)
            _ if test => Vec::new(),
            _ => FAULT_KINDS.iter().map(|s| s.to_string()).collect(),
        };
        let mut knobs = Vec::new();
        for k in arr(m.get("knobs")) {
            let safe = pstr(
                k.get("safe")
                    .or_else(|| k.get("default"))
                    .unwrap_or(&Value::Null),
            );
            let vals: Vec<String> = arr(k.get("values"))
                .iter()
                .map(pstr)
                .filter(|v| *v != safe)
                .collect();
            let tok = str_of(k.get("token").unwrap_or(&Value::Null));
            if RESERVED_TOKENS.contains(&tok.as_str()) {
                let mut r = RESERVED_TOKENS.to_vec();
                r.sort();
                return Err(format!(
                    "manifest_space: knob token {} collides with a built-in schedule token \
                     (reserved: {}); rename the knob",
                    crate::py::repr(&tok),
                    r.join(" ")
                ));
            }
            knobs.push((tok, safe, vals));
        }
        let name = m.get("name").map(str_of).unwrap_or_else(|| "?".to_string());
        let storage: Vec<_> = hydo_manifest::storage::of_manifest(&m)
            .into_iter()
            .filter(|(n, _)| !jobs.contains(n))
            .collect();
        let storage_svcs: Vec<String> = storage.iter().map(|(n, _)| n.clone()).collect();
        let own_fs_svcs: Vec<String> = storage
            .iter()
            .filter(|(_, s)| s.size_mib.is_some())
            .map(|(n, _)| n.clone())
            .collect();
        // Milestone 238: the services an upgrade (U=) can switch, never a one-shot job; a
        // version's name may be a {{param}}, resolved with the defaults here and with the
        // image's values by `with_params`
        let versions_raw: Vec<(String, String, Vec<String>)> = services
            .iter()
            .filter_map(|s| {
                let others: Vec<String> = arr(s.get("versions"))
                    .iter()
                    .map(|v| str_of(v.get("name").unwrap_or(&Value::Null)))
                    .collect();
                (!others.is_empty()).then(|| {
                    (
                        name_of(s),
                        str_of(s.get("version").unwrap_or(&Value::Null)),
                        others,
                    )
                })
            })
            .collect();
        let versions = resolve_versions(&versions_raw, &m, &[]);
        Ok(Space {
            without: Vec::new(),
            clock_svcs,
            versions,
            versions_raw,
            jobs,
            clock_points,
            test,
            storage_svcs,
            own_fs_svcs,
            groups,
            addr_svcs,
            m,
            name,
            compose,
            svcs,
            ported,
            links,
            fc_pairs,
            pf_targets,
            steps,
            faults,
            knobs,
        })
    }

    /// manifest_space.load(manifest=path).
    pub fn from_path(path: &Path) -> Result<Space, String> {
        let (m, meta) = hydo_manifest::for_explorer(path).map_err(|e| e.message)?;
        Space::new(m, meta)
    }

    /// Space(text, "hydo.yaml", compose=meta): the manifest an image carries.
    pub fn from_text(text: &str, compose: Option<Value>) -> Result<Space, String> {
        let (man, meta) =
            hydo_manifest::from_embedded_meta(text, compose.as_ref()).map_err(|e| e.message)?;
        Space::new(man.data, meta)
    }

    /// [`Space::from_text`] with the image's parameter values (`/etc/hydo/params`) in `guest:`:
    /// a manifest whose `guest:` names a parameter, such as `cpu: "{{cpu}}"`, is read as it was
    /// built (Milestone 303). Without `params:` in the manifest this is [`Space::from_text`].
    pub fn from_text_params(
        text: &str,
        compose: Option<Value>,
        params: &[(String, String)],
    ) -> Result<Space, String> {
        let (man, meta) = hydo_manifest::from_embedded_meta_params(text, compose.as_ref(), params)
            .map_err(|e| e.message)?;
        Space::new(man.data, meta)
    }

    /// The version names with the image's parameter values (`/etc/hydo/params`, Milestone 238):
    /// the image was built with them, so `U=` must name its versions as built.
    pub fn with_params(mut self, params: &[(String, String)]) -> Space {
        self.versions = resolve_versions(&self.versions_raw, &self.m, params);
        self
    }

    pub fn has_fault(&self, k: &str) -> bool {
        self.faults.iter().any(|f| f == k)
    }

    /// Whether the project's `faults:` lets the explorer draw kind `k` at all (Milestone 400):
    /// the storage kinds also without a `faults:` list, `protocol` where the project has fakes,
    /// proxies or emulators to fault.
    pub fn kind_allowed(&self, k: &str) -> bool {
        match k {
            "corrupt" => self.storage_fault_allowed(k) && !self.storage_svcs.is_empty(),
            "powerloss" => self.storage_fault_allowed(k) && !self.own_fs_svcs.is_empty(),
            "protocol" => !self.pf_targets.is_empty(),
            _ => self.has_fault(k),
        }
    }

    /// `hydo explore --without <kind>[,<kind>...]` (Milestone 400): the explorer draws no fault
    /// of these kinds, and since every schedule it renders, a shrink candidate's too, goes
    /// through [`Space::restrict`], the shrinker never puts one back. The schedules are those of
    /// a copy of the manifest whose `faults:` leaves the kinds out. Err: one line per kind that
    /// is unknown or that the project's `faults:` does not allow.
    pub fn leave_out(&mut self, kinds: &[String]) -> Result<(), Vec<String>> {
        let mut bad = Vec::new();
        for k in kinds {
            if !hydo_manifest::FAULT_KINDS.contains(&k.as_str()) {
                bad.push(format!(
                    "hydo explore: --without {k}: no such fault kind (the kinds: {})",
                    hydo_manifest::FAULT_KINDS.join(", ")
                ));
            } else if !self.kind_allowed(k) {
                bad.push(format!(
                    "hydo explore: --without {k}: the project's faults: does not allow {k}, so \
                     the explorer draws none; leave it out of --without (faults: {})",
                    if self.faults.is_empty() {
                        "none".to_string()
                    } else {
                        self.faults.join(", ")
                    }
                ));
            }
        }
        if !bad.is_empty() {
            return Err(bad);
        }
        for k in kinds {
            if !self.without.contains(k) {
                self.without.push(k.clone());
            }
        }
        self.faults.retain(|f| !kinds.contains(f));
        Ok(())
    }

    /// Whether `hydo explore --without` names kind `k`.
    pub fn left_out(&self, k: &str) -> bool {
        self.without.iter().any(|w| w == k)
    }

    /// A storage fault kind (`corrupt`, `powerloss`) is drawn when the manifest's `faults:` lists
    /// it, or when the manifest has no `faults:` list (its `storage:` is then the opt-in).
    /// Never when `--without` names it (Milestone 400).
    pub fn storage_fault_allowed(&self, k: &str) -> bool {
        if self.left_out(k) {
            return false;
        }
        match self.m.get("faults") {
            Some(v) if truthy(v) => self.has_fault(k),
            _ => true,
        }
    }

    /// freeze_match: as (string, direction): '<' replies, '>' requests, None either.
    pub fn fc_match(&self) -> Vec<(String, Option<char>)> {
        match self.m.get("freeze_match") {
            Some(Value::Object(o)) => {
                let mut out: Vec<(String, Option<char>)> = arr(o.get("replies"))
                    .iter()
                    .map(|x| (str_of(x), Some('<')))
                    .collect();
                out.extend(
                    arr(o.get("requests"))
                        .iter()
                        .map(|x| (str_of(x), Some('>'))),
                );
                out
            }
            Some(v) if truthy(v) => arr(Some(v)).iter().map(|x| (str_of(x), None)).collect(),
            _ => Vec::new(),
        }
    }

    /// True when the workload is the test composer's (the explorer then draws W=).
    pub fn composed(&self) -> bool {
        self.compose
            .as_ref()
            .is_some_and(|c| truthy(c) && c.get("composed").is_some_and(truthy))
    }

    /// [`Space::plain_with`] without the options that draw kinds of their own.
    pub fn plain(&self, new_faults: bool, strategy: &str) -> String {
        self.plain_with(&Drawn {
            new_faults,
            strategy: strategy.to_string(),
            ..Drawn::default()
        })
    }

    /// The fault kinds the explorer draws in this space, in words, as one line for a person
    /// (Milestone 247; before, `hydo explore` printed [`Space::describe`] as JSON). The random
    /// and swarm strategies draw pauses, clock jumps and one-way network faults only with
    /// `--new-faults`; the line says what that option adds. Milestone 301: the options that draw
    /// kinds of their own (`--protocol-faults` and the others of [`Drawn`]) are in the list too,
    /// and a kind of the project's `faults:` that only such an option draws names the option
    /// (0.4.0's trial: "none of the project's kinds", and then `H=` faults).
    pub fn plain_with(&self, o: &Drawn) -> String {
        // Milestone 345: an aimed exploration draws no fault; its grid has a line of its own
        if o.aimed {
            return format!(
                "hydo explore: it draws no fault: each schedule is one reaction of \
                 --reactive-at ({}: {}).",
                if self.svcs.len() == 1 {
                    "service"
                } else {
                    "services"
                },
                self.svcs.join(", ")
            );
        }
        // Milestone 559 (tentative number): the races draw no fault either
        if o.strategy == "races" {
            return "hydo explore: it draws no fault: --strategy races makes concurrent requests \
                    meet, with lockstep slots on the services' ports and several commands in \
                    every round (hydo guide races)."
                .to_string();
        }
        let (new_faults, strategy) = (o.new_faults, o.strategy.as_str());
        let words = kind_words;
        let all = new_faults || matches!(strategy, "swarm-pos" | "process");
        let mut on: Vec<String> = Vec::new();
        let mut more: Vec<&str> = Vec::new();
        let mut by_default: Vec<String> = Vec::new();
        // Milestone 401: `term`, the graceful stops, come as a share of the kills
        for k in [
            "kill", "network", "cut", "disk", "pause", "clock", "oneway", "term",
        ] {
            if !self.has_fault(k) {
                continue;
            }
            if all || matches!(k, "kill" | "network" | "cut" | "disk" | "term") {
                on.push(words(k).to_string());
                if o.new_faults_default && matches!(k, "pause" | "clock" | "oneway") {
                    by_default.push(words(k).to_string());
                }
            } else {
                more.push(words(k));
            }
        }
        // the kinds that options draw: (on, the words, the option, a kind of `faults:` it draws)
        let opts: [(bool, &str, &str, &[&str]); 8] = [
            (
                o.protocol,
                "faults of the outside services",
                "--protocol-faults",
                &["protocol"],
            ),
            (o.grpc, "gRPC faults", "--grpc-faults", &[]),
            (
                o.storage,
                "storage faults",
                "--storage-faults",
                &["corrupt", "powerloss"],
            ),
            (o.cluster, "faults of the groups", "--cluster-faults", &[]),
            (
                o.workload_pauses,
                "pauses of the workload",
                "--pause-workload",
                &[],
            ),
            (
                o.thread_pauses,
                "pauses of the workload's threads",
                "--pause-thread",
                &[],
            ),
            (o.upgrades, "upgrades", "--upgrades", &[]),
            (
                o.block,
                "faults of the disk's blocks",
                "--block-faults",
                &[],
            ),
        ];
        let mut ask: Vec<(&str, &str)> = Vec::new();
        for (on_, w, opt, kinds) in opts {
            if on_ {
                on.push(w.to_string());
            } else if kinds.iter().any(|k| self.has_fault(k)) {
                ask.push((opt, w));
            }
        }
        // Milestone 375: one service's own clock, for the services with `clock: own`
        if !self.clock_svcs.is_empty() && self.has_fault("clock") {
            let w = "steps and drifts of one service's own clock";
            if o.service_clocks {
                on.push(w.to_string());
            } else {
                ask.push(("--service-clocks", w));
            }
        }
        // Milestone 393: named only when given, so the line of an exploration without them stays
        if o.answer_faults && !self.pf_targets.is_empty() {
            on.push("answers in another order and requests sent twice".to_string());
        }
        if o.link_cuts && link_cut_target(self).is_some() {
            on.push("cuts of the browser's network while a step runs".to_string());
        }
        // Milestone 401: named only when given
        if o.setup_faults && hydo_manifest::browser::walks(&self.m) {
            on.push("power cuts and kills right after the writes of the walk's setup".to_string());
        }
        if !self.knobs.is_empty() {
            let toks: Vec<&str> = self.knobs.iter().map(|(t, _, _)| t.as_str()).collect();
            on.push(format!(
                "your setting{} {}",
                if toks.len() == 1 { "" } else { "s" },
                toks.join(", ")
            ));
        }
        let list = |xs: &[String]| -> String {
            match xs {
                [] => String::new(),
                [x] => x.clone(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            }
        };
        let mut s = if on.is_empty() {
            "hydo explore: it draws no fault".to_string()
        } else {
            format!("hydo explore: the faults it draws: {}", list(&on))
        };
        if !self.svcs.is_empty() {
            s.push_str(&format!(
                " (service{}: {})",
                if self.svcs.len() == 1 { "" } else { "s" },
                self.svcs.join(", ")
            ));
        }
        s.push('.');
        if !more.is_empty() {
            let more: Vec<String> = more.iter().map(|m| m.to_string()).collect();
            s.push_str(&format!(" --new-faults adds {}.", list(&more)));
        }
        if !by_default.is_empty() {
            s.push_str(&format!(
                " It draws {} by default from the fingerprint epoch 10 on; --no-new-faults leaves \
                 them out.",
                list(&by_default)
            ));
        }
        for (opt, w) in ask {
            s.push_str(&format!(" {opt} adds {w}."));
        }
        // Milestone 400: what `--without` left out
        if !self.without.is_empty() {
            let gone: Vec<String> = self.without.iter().map(|k| kind_words(k).into()).collect();
            s.push_str(&format!(
                " It leaves out {} (--without {}).",
                list(&gone),
                self.without.join(",")
            ));
        }
        s
    }

    /// Milestone 521: a warning, when the project's `faults:` list names pauses, clock jumps or
    /// one-way network faults and the exploration's strategy draws them only with
    /// `--new-faults` (the default `random` and `swarm`). The default stays: a strategy that
    /// drew them would give every seed of every recorded exploration another schedule. Campaign
    /// T explored ten apps with such a list and drew none of them; the first line of the
    /// exploration named the option among the other kinds, which is easy to miss. `hydo
    /// explore` prints this before the runs and again at the end. None when the manifest has no
    /// `faults:` list (every kind is the default), when no such kind is listed, or when the
    /// options draw them.
    pub fn listed_not_drawn(&self, o: &Drawn) -> Option<String> {
        if o.aimed
            || o.new_faults
            || matches!(o.strategy.as_str(), "swarm-pos" | "process" | "races")
        {
            return None;
        }
        if !self.m.get("faults").is_some_and(truthy) {
            return None;
        }
        let kinds: Vec<&str> = ["pause", "clock", "oneway"]
            .into_iter()
            .filter(|k| self.has_fault(k))
            .collect();
        let words: Vec<&str> = kinds.iter().map(|k| kind_words(k)).collect();
        let list = match words.as_slice() {
            [] => return None,
            [x] => x.to_string(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        };
        Some(format!(
            "hydo explore: the project's faults: lists {list}, but the strategy {} draws them only \
             with --new-faults, so this exploration tests none of them; add --new-faults (or use \
             --strategy process, which draws them itself) to test them too",
            if o.strategy.is_empty() {
                "random"
            } else {
                o.strategy.as_str()
            }
        ))
    }

    /// `describe()`: the fault space as JSON (`fault-space.json` in the exploration's folder).
    pub fn describe(&self) -> Value {
        let mut d = Map::new();
        d.insert("project".into(), json!(self.name));
        d.insert("services".into(), json!(self.svcs));
        let mut net = self.ported.clone();
        net.extend(self.links.iter().cloned());
        d.insert("network".into(), json!(net));
        d.insert("steps".into(), json!(self.steps));
        d.insert("faults".into(), json!(self.faults));
        if !self.without.is_empty() {
            d.insert("without".into(), json!(self.without));
        }
        let mut k = Map::new();
        for (t, s, v) in &self.knobs {
            k.insert(t.clone(), json!({"safe": s, "relaxed": v}));
        }
        d.insert("knobs".into(), Value::Object(k));
        if !self.groups.is_empty() {
            d.insert(
                "groups".into(),
                json!(self
                    .groups
                    .iter()
                    .map(|g| format!("{}:{}", g.name, g.members.join(",")))
                    .collect::<Vec<_>>()),
            );
        }
        if !self.pf_targets.is_empty() {
            d.insert(
                "protocol_targets".into(),
                json!(self
                    .pf_targets
                    .iter()
                    .map(|t| {
                        let mut ks = t.req.clone();
                        ks.extend(t.hook.iter().cloned());
                        format!("{}:{}", t.name, ks.join("/"))
                    })
                    .collect::<Vec<_>>()),
            );
        }
        if self.composed() {
            let c = self.compose.as_ref().expect("composed");
            let ids: Vec<Value> = arr(c.get("commands"))
                .iter()
                .map(|x| x.get("id").cloned().unwrap_or(Value::Null))
                .collect();
            let checks: Vec<Value> = arr(c.get("checks"))
                .iter()
                .map(|x| x.get("name").cloned().unwrap_or(Value::Null))
                .collect();
            d.insert(
                "composer".into(),
                json!({"commands": ids, "checks": checks, "params": c.get("params").cloned().unwrap_or(Value::Null)}),
            );
        }
        if self.has_fault("freeze") {
            d.insert(
                "freeze_pairs".into(),
                json!(self
                    .fc_pairs
                    .iter()
                    .map(|(a, b)| format!("{a}>{b}"))
                    .collect::<Vec<_>>()),
            );
            d.insert(
                "freeze_match".into(),
                json!(self
                    .fc_match()
                    .iter()
                    .map(|(x, d)| format!(
                        "{}{}",
                        match d {
                            Some('<') => "reply:",
                            Some('>') => "request:",
                            _ => "",
                        },
                        x
                    ))
                    .collect::<Vec<_>>()),
            );
        }
        Value::Object(d)
    }

    /// Rebind the explorer's generator fields (manifest_space.Space.apply).
    pub fn apply(self, ex: &mut Ex) {
        let dash = || vec!["-".to_string()];
        ex.svcs = if self.svcs.is_empty() {
            dash()
        } else {
            self.svcs.clone()
        };
        let mut net = self.ported.clone();
        net.extend(self.links.iter().cloned());
        ex.net_svcs = if !net.is_empty() {
            net
        } else if !self.svcs.is_empty() {
            self.svcs.clone()
        } else {
            dash()
        };
        ex.pause_svcs = ex.svcs.clone();
        // a test workload's few steps: drawn as for 4, folded into its own (restrict)
        ex.norders = if self.test {
            self.steps.max(4)
        } else {
            self.steps
        };
        let pairs: Vec<(String, KV)> = self
            .knobs
            .iter()
            .flat_map(|(t, _, vals)| vals.iter().map(move |v| (t.clone(), KV::Str(v.clone()))))
            .collect();
        ex.knobs = if pairs.is_empty() {
            vec![("-".to_string(), KV::Str(String::new()))]
        } else {
            pairs
        };
        ex.knob_tokens = self.knobs.iter().map(|(t, _, _)| t.clone()).collect();
        ex.clock_points = self.clock_points.clone();
        if self.has_fault("freeze") {
            ex.fc_pairs = self.fc_pairs.clone();
            ex.fc_match = self.fc_match();
        }
        if !self.pf_targets.is_empty() {
            ex.pf_targets = self.pf_targets.clone();
        }
        ex.space = Some(self);
    }

    /// Drop what this project does not allow. Idempotent; never adds anything.
    pub fn restrict(&self, s: &S) -> S {
        let mut s = s.clone();
        if !self.has_fault("kill") {
            s.k = None;
        }
        // Milestone 401: a graceful stop needs `term` in faults:
        if s.kt && !self.has_fault("term") {
            s.k = None;
        }
        if s.k.is_none() {
            s.kt = false;
        }
        // Milestone 401: a change of members needs a group with remove: (and add: for +back)
        if s.j
            .as_ref()
            .is_some_and(|j| !self.member_target_ok(&j.0, j.2.is_some()))
        {
            s.j = None;
        }
        // a pause of the workload's own tree (`--pause-workload`, Milestone 216) is no fault
        // kind of `faults:`: the option asks for it, as `--timing` asks for tick jitter
        // (Milestone 400: `--without pause` leaves it out too)
        let wp =
            matches!(&s.p, Some(Pause::Timed(t, ..)) if is_workload(t)) && !self.left_out("pause");
        if !self.has_fault("pause") && !wp {
            s.p = None;
        }
        if !self.has_fault("network") {
            s.n = None;
        }
        if !self.has_fault("oneway") {
            s.o = None;
        }
        if !self.has_fault("clock") {
            s.t = None;
            s.tp = None;
        }
        let net_ok = |x: &str| {
            self.ported.iter().any(|p| p == x)
                || self.links.iter().any(|p| p == x)
                || self.partition_ok(x)
        };
        if s.n.as_ref().is_some_and(|n| !net_ok(&n.0)) {
            s.n = None;
        }
        if s.o.as_ref().is_some_and(|o| !net_ok(&o.0)) {
            s.o = None;
        }
        if let Some(f) = &s.f {
            let svc_ok = self.svcs.contains(&f.svc);
            let peer_ok = self.svcs.contains(&f.peer) || f.peer == "workload";
            if !self.has_fault("freeze") || !svc_ok || !peer_ok {
                s.f = None;
            }
        }
        if !s.h.is_empty() {
            s.h.retain(|h| self.pf_targets.iter().any(|t| t.name == h.target));
        }
        // Milestone 400: `--without protocol`
        if self.left_out("protocol") {
            s.h.clear();
        }
        if s.k
            .as_ref()
            .is_some_and(|k| k.0 == "-" || !self.target_ok(&k.0))
        {
            s.k = None;
        }
        if s.p
            .as_ref()
            .is_some_and(|p| p.svc() == "-" || !self.target_ok(p.svc()))
        {
            s.p = None;
        }
        if s.x
            .as_ref()
            .is_some_and(|x| x.0 == "-" || !self.target_ok(&x.0))
        {
            s.x = None;
        }
        if s.g.as_ref().is_some_and(|g| {
            !self.storage_fault_allowed("corrupt") || !self.storage_target_ok(&g.svc)
        }) {
            s.g = None;
        }
        if s.l.as_ref().is_some_and(|l| {
            !self.storage_fault_allowed("powerloss") || !self.own_fs_svcs.contains(&l.0)
        }) {
            s.l = None;
        }
        // Milestone 313: a torn write needs the cut disk and the kind `cut`; the other block
        // faults are the kind `disk`
        let cut_ok = s.disk == "cut" && self.has_fault("cut");
        let disk_ok = self.has_fault("disk");
        s.blk.retain(|b| {
            if b.starts_with("torn=") {
                cut_ok
            } else {
                disk_ok
            }
        });
        if (s.disk_is("lying") || s.disk_is("ioerr")) && !self.has_fault("disk") {
            s.disk = if s.disk_is("lying") && self.has_fault("cut") {
                "cut".into()
            } else {
                "none".into()
            };
        }
        if s.disk == "cut" && !self.has_fault("cut") {
            s.disk = "none".into();
        }
        if s.disk == "none" || s.disk_is("ioerr") {
            s.c = None;
        }
        // M139: a reaction whose action the manifest does not allow, or on a service it does not
        // have, goes (a cut like C=: with the cut disk only)
        let disk_cut = s.disk == "cut";
        s.a.retain(|a| match a.kind() {
            "cut" => disk_cut && self.has_fault("cut"),
            "kill" => {
                self.has_fault("kill") && a.svc().is_some_and(|v| self.svcs.iter().any(|x| x == v))
            }
            "stop" | "cont" => {
                self.has_fault("pause") && a.svc().is_some_and(|v| self.svcs.iter().any(|x| x == v))
            }
            // Milestone 401: one service's graceful stop
            "term" => {
                self.has_fault("term") && a.svc().is_some_and(|v| self.svcs.iter().any(|x| x == v))
            }
            // Milestone 355: one service's power loss, where L= may go
            "powerloss" => {
                self.has_fault("powerloss")
                    && a.svc()
                        .is_some_and(|v| self.storage_svcs.iter().any(|x| x == v))
            }
            _ => false,
        });
        // single upper-case keys other than K N C P T O F H: knobs only when the manifest has the
        // token; B only with buggify: true; W only for a composed plan; Q and X never.
        let tokens: Vec<&str> = self.knobs.iter().map(|(t, _, _)| t.as_str()).collect();
        s.knobs
            .retain(|(t, _)| t != "-" && (!is_single_upper(t) || tokens.contains(&t.as_str())));
        if s.b.is_some() && self.m.get("buggify") != Some(&Value::Bool(true)) {
            s.b = None;
        }
        if s.w.is_some() && !self.composed() {
            s.w = None;
        }
        s.cq = None;
        s.x = None;
        if self.test {
            self.fold_steps(&mut s);
        }
        s
    }

    /// A test workload (M205): the generators drew steps as for 4 or more; every fault's step is
    /// folded into the workload's own (0..=steps; a cut 1..=steps), and a window or a down time
    /// shortened to end by the last step. Idempotent: a step already inside is kept.
    fn fold_steps(&self, s: &mut S) {
        let n = self.steps.max(1);
        let at = |v: i64| v.rem_euclid(n + 1);
        if let Some(c) = s.c.as_mut() {
            *c = 1 + (*c - 1).rem_euclid(n);
        }
        if let Some(t) = s.t.as_mut() {
            t.0 = at(t.0);
        }
        if let Some(k) = s.k.as_mut() {
            k.1 = at(k.1);
            k.2 = k.2.clamp(1, (n - k.1).max(1));
        }
        if let Some(p) = s.p.as_mut() {
            match p {
                Pause::Plus(_, a, d) => {
                    *a = at(*a);
                    *d = (*d).clamp(1, (n - *a).max(1));
                }
                // a pause of the workload (Milestone 216) in a step where the workload runs
                Pause::Timed(t, a, _, _) if is_workload(t) => *a = a.rem_euclid(n),
                Pause::Timed(_, a, _, _) => *a = at(*a),
            }
        }
        if let Some(w) = s.n.as_mut() {
            w.1 = at(w.1);
            w.2 = w.2.clamp(w.1 + 1, n.max(w.1 + 1));
        }
        if let Some(w) = s.o.as_mut() {
            w.1 = at(w.1);
            w.2 = w.2.clamp(w.1 + 1, n.max(w.1 + 1));
        }
        if let Some(f) = s.f.as_mut() {
            f.step = at(f.step);
        }
        for h in s.h.iter_mut() {
            h.a = at(h.a);
            h.b = h.b.clamp(h.a + 1, n.max(h.a + 1));
        }
        if let Some(g) = s.g.as_mut() {
            g.at = at(g.at);
        }
        if let Some(l) = s.l.as_mut() {
            l.1 = at(l.1);
            l.2 = l.2.clamp(1, (n - l.1).max(1));
        }
        if let Some(j) = s.j.as_mut() {
            j.1 = at(j.1);
        }
        for a in s.a.iter_mut() {
            a.at = at(a.at);
        }
    }

    /// A G= target whose every service has `storage:` (Milestone 245: a list, or a group's
    /// selector over a group whose members all have it; a plain service as before).
    pub fn storage_target_ok(&self, t: &str) -> bool {
        if let Some((g, _)) = t.split_once('.') {
            return self
                .groups
                .iter()
                .find(|x| x.name == g)
                .is_some_and(|x| x.members.iter().all(|m| self.storage_svcs.contains(m)));
        }
        t.split(',')
            .all(|x| self.storage_svcs.iter().any(|s| s == x))
    }

    /// The groups whose every member has `storage:` (the G= selectors `--corrupt-several` draws).
    pub fn storage_groups(&self) -> Vec<&SpaceGroup> {
        self.groups
            .iter()
            .filter(|g| {
                !g.members.is_empty() && g.members.iter().all(|m| self.storage_svcs.contains(m))
            })
            .collect()
    }

    /// A K=, P= or X= target this project has (M195): a plain service is left to the other
    /// filters (as before); a list names only its services, a selector only its groups.
    /// Milestone 401: a `J=` target: a selector of a group with `remove:`, or members that are
    /// each in such a group; with `+back` (`back`) the group has `add:` too.
    pub fn member_target_ok(&self, t: &str, back: bool) -> bool {
        let ok = |g: &SpaceGroup| g.remove && (!back || g.add);
        if let Some((g, _)) = t.split_once('.') {
            return self.groups.iter().any(|x| x.name == g && ok(x));
        }
        t.split(',').all(|m| {
            self.groups
                .iter()
                .any(|g| ok(g) && g.members.iter().any(|x| x == m))
        })
    }

    fn target_ok(&self, t: &str) -> bool {
        if is_workload(t) {
            return true;
        }
        if let Some((g, _)) = t.split_once('.') {
            return self.groups.iter().any(|x| x.name == g);
        }
        if t.contains(',') {
            return t.split(',').all(|x| self.svcs.iter().any(|s| s == x));
        }
        true
    }

    /// An N= partition this project can cut (M195): components of services with `addr:`, or a
    /// shape over a group whose members all have `addr:`.
    fn partition_ok(&self, t: &str) -> bool {
        if t.contains('/') {
            return t
                .split('/')
                .flat_map(|c| c.split(','))
                .all(|x| self.addr_svcs.iter().any(|s| s == x));
        }
        match t.split_once('.') {
            Some((g, _)) => self.groups.iter().any(|x| x.name == g && x.linked),
            None => false,
        }
    }

    pub fn check_sweep(&self, name: &str) -> Result<(), String> {
        let kinds: &[&str] = match name {
            "kill" => &["kill"],
            "cut" => &["cut"],
            "net" => &["network"],
            "killcut" => &["kill", "cut"],
            "pause" => &["pause"],
            "clock" => &["clock"],
            "oneway" => &["oneway"],
            "freeze" => &["freeze"],
            _ => &[],
        };
        let need: Vec<&&str> = kinds.iter().filter(|k| !self.has_fault(k)).collect();
        if name == "protocol" && self.pf_targets.is_empty() {
            return Err("manifest_space: sweep protocol needs fakes: or proxies: (and `protocol` in faults:, if listed)".into());
        }
        if !need.is_empty()
            || ((name == "net" || name == "oneway")
                && self.ported.is_empty()
                && self.links.is_empty())
        {
            let listed = match name {
                "kill" | "cut" | "net" | "killcut" | "pause" | "clock" | "oneway" | "freeze"
                | "protocol" => format!(
                    "[{}]",
                    kinds
                        .iter()
                        .map(|k| crate::py::repr(k))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                _ => "None".into(),
            };
            return Err(format!(
                "manifest_space: sweep {} needs fault kinds {} and a service with a port; {} allows [{}]",
                crate::py::repr(name),
                listed,
                self.name,
                self.faults
                    .iter()
                    .map(|k| crate::py::repr(k))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(())
    }

    pub fn unsafe_knob(&self, s: &S) -> bool {
        self.knobs
            .iter()
            .any(|(t, safe, _)| s.knob(t).is_some_and(|v| v.to_string() != *safe))
    }
}

fn is_single_upper(t: &str) -> bool {
    let mut c = t.chars();
    matches!((c.next(), c.next()), (Some(ch), None) if ch.is_uppercase())
}

/// network: bridge: links only between services that talk (depends_on), see manifest_space._links.
/// `meshes`: the members of each group with `links: all` (Milestone 374), which talk to each other
/// without naming each other in depends_on; none for a manifest without the key.
fn bridge_links(services: &[Value], meshes: &[Vec<String>]) -> Vec<String> {
    let names: Vec<String> = services
        .iter()
        .filter(|s| get(s, "addr").is_some_and(truthy))
        .map(|s| str_of(s.get("name").unwrap_or(&Value::Null)))
        .collect();
    let deps = |n: &str| -> Vec<String> {
        services
            .iter()
            .find(|s| s.get("name").map(str_of).as_deref() == Some(n))
            .map(|s| arr(s.get("depends_on")).iter().map(str_of).collect())
            .unwrap_or_default()
    };
    let mesh = |a: &str, b: &str| {
        meshes
            .iter()
            .any(|g| g.iter().any(|x| x == a) && g.iter().any(|x| x == b))
    };
    let talk = |a: &str, b: &str| {
        deps(a).iter().any(|x| x == b) || deps(b).iter().any(|x| x == a) || mesh(a, b)
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (i, a) in names.iter().enumerate() {
        for b in &names[i + 1..] {
            if talk(a, b) {
                pairs.push((a.clone(), b.clone()));
            }
        }
    }
    let iso: Vec<String> = if pairs.is_empty() {
        for (i, a) in names.iter().enumerate() {
            for b in &names[i + 1..] {
                pairs.push((a.clone(), b.clone()));
            }
        }
        if names.len() > 2 {
            names.clone()
        } else {
            Vec::new()
        }
    } else {
        names
            .iter()
            .filter(|a| pairs.iter().filter(|(x, y)| x == *a || y == *a).count() >= 2)
            .cloned()
            .collect()
    };
    let mut out: Vec<String> = pairs.iter().map(|(a, b)| format!("{a}-{b}")).collect();
    out.extend(iso.iter().map(|a| format!("{a}-*")));
    out
}

/// (svc, peer) pairs for F= (manifest_space._fc_pairs).
fn fc_pairs(services: &[Value]) -> Vec<(String, String)> {
    let names: Vec<String> = services
        .iter()
        .map(|s| str_of(s.get("name").unwrap_or(&Value::Null)))
        .collect();
    let by = |n: &str| {
        services
            .iter()
            .find(|s| s.get("name").map(str_of).as_deref() == Some(n))
    };
    let ported = |n: &str| by(n).is_some_and(|s| get(s, "port").is_some_and(truthy));
    let ok = |a: &str, b: &str| a != b && ported(b);
    let closure = |a: &str| -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        let mut todo: Vec<String> = by(a)
            .map(|s| arr(s.get("depends_on")).iter().map(str_of).collect())
            .unwrap_or_default();
        while !todo.is_empty() {
            let d = todo.remove(0);
            if let Some(sd) = by(&d) {
                if !seen.contains(&d) {
                    seen.push(d.clone());
                    todo.extend(arr(sd.get("depends_on")).iter().map(str_of));
                }
            }
        }
        seen
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for a in &names {
        for b in closure(a) {
            if ok(a, &b) {
                pairs.push((a.clone(), b));
            }
        }
    }
    if pairs.is_empty() {
        for a in &names {
            for b in &names {
                if ok(a, b) {
                    pairs.push((a.clone(), b.clone()));
                }
            }
        }
    }
    if pairs.is_empty() {
        for a in &names {
            if ported(a) {
                pairs.push((a.clone(), "workload".into()));
            }
        }
    }
    pairs
}

/// H= targets (manifest_space._pf_targets).
fn pf_targets(m: &Value) -> Vec<PfTarget> {
    if let Some(f) = m.as_object().and_then(|o| o.get("faults")) {
        let listed = arr(Some(f));
        if !listed.iter().any(|x| x.as_str() == Some("protocol")) {
            return Vec::new();
        }
    }
    let svec = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out = Vec::new();
    for e in arr(m.get("fakes")) {
        let proto = e
            .get("protocol")
            .map(str_of)
            .unwrap_or_else(|| "http".into());
        for r in arr(e.get("routes")) {
            out.push(PfTarget {
                name: format!(
                    "{}.{}",
                    str_of(e.get("name").unwrap_or(&Value::Null)),
                    str_of(r.get("name").unwrap_or(&Value::Null))
                ),
                req: svec(&PF_REQ_KINDS),
                hook: if get(&r, "webhook").is_some_and(truthy) {
                    svec(&PF_HOOK_KINDS)
                } else {
                    Vec::new()
                },
                proto: proto.clone(),
                statuses: match r.get("errors") {
                    Some(Value::Object(o)) => o.keys().filter_map(|k| k.parse().ok()).collect(),
                    _ => Vec::new(),
                },
            });
        }
    }
    for e in arr(m.get("proxies")) {
        let proto = e
            .get("protocol")
            .map(str_of)
            .unwrap_or_else(|| "http".into());
        let name = str_of(e.get("name").unwrap_or(&Value::Null));
        if proto == "tcp" {
            out.push(PfTarget {
                name,
                req: svec(&PF_TCP_KINDS),
                hook: Vec::new(),
                proto: "tcp".into(),
                statuses: Vec::new(),
            });
            continue;
        }
        out.push(PfTarget {
            name: name.clone(),
            req: svec(&PF_REQ_KINDS),
            hook: Vec::new(),
            proto: proto.clone(),
            statuses: Vec::new(),
        });
        for r in arr(e.get("routes")) {
            out.push(PfTarget {
                name: format!("{}.{}", name, str_of(r.get("name").unwrap_or(&Value::Null))),
                req: svec(&PF_REQ_KINDS),
                hook: Vec::new(),
                proto: proto.clone(),
                // an http proxy's route may declare error answers too (Milestone 329: the s3
                // emulator's conditional writes answer 412)
                statuses: match r.get("errors") {
                    Some(Value::Object(o)) => o.keys().filter_map(|k| k.parse().ok()).collect(),
                    _ => Vec::new(),
                },
            });
        }
    }
    out
}

/// The routes `--answer-faults` draws on (Milestone 393): each `<fake>.<route>` and
/// `<proxy>.<route>` of an HTTP fake or proxy, with its method (`GET`, `POST`, ...; `*` for a
/// route of any method), in the manifest's order.
pub fn answer_routes(m: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in arr(m.get("fakes"))
        .iter()
        .chain(arr(m.get("proxies")).iter())
    {
        let proto = e
            .get("protocol")
            .map(str_of)
            .unwrap_or_else(|| "http".into());
        if proto != "http" {
            continue;
        }
        let name = str_of(e.get("name").unwrap_or(&Value::Null));
        for r in arr(e.get("routes")) {
            let method = r
                .get("method")
                .map(str_of)
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| "*".into());
            out.push((
                format!("{name}.{}", str_of(r.get("name").unwrap_or(&Value::Null))),
                method.to_uppercase(),
            ));
        }
    }
    out
}

/// The service `--link-cuts` cuts (Milestone 393): the browser of `browser:`, with `network:
/// bridge` and `network` allowed by `faults:` (or no `faults:` list).
pub fn link_cut_target(sp: &Space) -> Option<String> {
    let bridge = sp.m.get("network").and_then(Value::as_str) == Some("bridge");
    let allowed = match sp.m.get("faults") {
        Some(v) if truthy(v) => sp.has_fault("network"),
        _ => true,
    };
    if !bridge || !allowed {
        return None;
    }
    hydo_manifest::browser::services(&sp.m).into_iter().next()
}

/// grpc_faults.targets_of(m): (target, method paths) of the manifest's gRPC proxies.
pub fn grpc_targets(m: Option<&Value>) -> Vec<(String, Vec<String>)> {
    let Some(m) = m else { return Vec::new() };
    if let Some(f) = m.as_object().and_then(|o| o.get("faults")) {
        if !arr(Some(f)).iter().any(|x| x.as_str() == Some("protocol")) {
            return Vec::new();
        }
    }
    let mut out = Vec::new();
    for e in arr(m.get("proxies")) {
        let proto = e
            .get("protocol")
            .map(str_of)
            .unwrap_or_else(|| "http".into());
        if proto != "grpc" {
            continue;
        }
        let name = str_of(e.get("name").unwrap_or(&Value::Null));
        let routes = arr(e.get("routes"));
        let paths: Vec<String> = routes
            .iter()
            .filter_map(|r| get(r, "path").filter(|p| truthy(p)).map(str_of))
            .filter(|p| !p.contains('*'))
            .collect();
        out.push((name.clone(), paths));
        for r in &routes {
            out.push((
                format!("{}.{}", name, str_of(r.get("name").unwrap_or(&Value::Null))),
                Vec::new(),
            ));
        }
    }
    out
}
