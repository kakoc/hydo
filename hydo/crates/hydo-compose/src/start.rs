//! Milestone 435: start what Docker starts, when the Compose file does not say the order.
//!
//! Docker Compose starts every service at once, and restarts a service with `restart: always`,
//! `unless-stopped` or `on-failure` until the services it needs answer. hydo starts the services
//! one at a time, in the order of `depends_on`, each after the ones before it are ready. A
//! Compose file without `depends_on` (Rocket.Chat's own) then started `rocketchat` first and
//! MongoDB only after `rocketchat` was ready, which never happened (open item 236). Two things
//! fix it here, both read from the Compose file alone:
//!
//! 1. **The services a service names.** A service without `depends_on` starts after the services
//!    that its environment, command or entrypoint names as a host: `mongodb://mongodb:27017`,
//!    `nats://nats:4222`, `db:5432`, `--host=db`, `user@db`, or a value that is just the name.
//!    A scheme (`mongodb://`) is not a host. An edge that would close a cycle is left out, so
//!    cluster nodes that name each other keep the Compose order.
//! 2. **One-shot containers.** A service that runs a command and ends (Rocket.Chat's
//!    `mongodb-init-container` and `mongodb-fix-permission-container`) is a job, not a server
//!    with a port check, when nothing marks it as a server: no service waits for it or names it,
//!    it has no `ports:`, `expose:` or `healthcheck:`, its restart policy lets it end
//!    (`on-failure`, `no`, or none), and its name says what it does once (`init`, `setup`,
//!    `migrate`, `seed`, `fix`, `create`, `bootstrap`, `provision`, `prepare`). Its command runs
//!    once:
//!    - in the `setup:` of each service that names a service the job names (the job then waits
//!      for those services: `mongodb-init-container` names `mongodb`, so it runs in the setup of
//!      `rocketchat`, which names `mongodb` too, after MongoDB is ready);
//!    - else in the `setup:` of each service that shares a named volume with it, before that
//!      service starts (`mongodb-fix-permission-container` owns `mongodb_data` for `mongodb`);
//!    - else in `provision:`, after every service is ready.
//!
//!    Docker never runs a one-shot container again once it ended with 0, also not after a
//!    reboot, so a mark on the data disk keeps a recovery boot from running it again
//!    (`rs.initiate` of a replica set fails the second time).

use crate::pyval::{as_list, pstr, Y};
// Milestone 526 (tentative number): the matcher moved to hydo-manifest, where the host
// controller reads it too (a restart's wait set in a manifest without depends_on)
use hydo_manifest::hostref::host_key;
pub use hydo_manifest::hostref::names_host;

/// The words of a service's name that say it does its work once.
const ONCE_WORDS: &[&str] = &[
    "init",
    "setup",
    "migrate",
    "migration",
    "migrations",
    "migrator",
    "seed",
    "seeder",
    "fix",
    "create",
    "bootstrap",
    "provision",
    "prepare",
];

/// Where one service runs a one-shot job.
#[derive(Clone, Debug, Default)]
pub struct Once {
    /// The job's Compose name.
    pub job: String,
    /// The Compose names of the services in whose `setup:` it runs; empty: `provision:`.
    pub runners: Vec<String>,
    /// The Compose names of the services it waits for (those it names).
    pub needs: Vec<String>,
    /// Why it is a one-shot job, for the comment.
    pub why: String,
    /// Where it runs and why, for the comment.
    pub where_: String,
}

/// The start order that the import adds to a Compose file without `depends_on`.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// For each service (Compose name): the services it starts after because it names them,
    /// each with the words that name it (`MONGO_URL`, `command`), in Compose order.
    pub named: Vec<(String, Vec<(String, String)>)>,
    /// For each service (Compose name): the one-shot jobs whose command runs in its setup.
    pub runs: Vec<(String, Vec<String>)>,
    /// The one-shot jobs found here.
    pub once: Vec<Once>,
    /// Milestone 556 (tentative number): the nodes of one cluster (Compose names, in Compose
    /// order): services of one image without `depends_on`, each named by or naming another of
    /// them as a host (`--retry-join=s2:8946`, `EVENTSTORE_GOSSIP_SEED=n2:2113`). Docker starts
    /// them at once, as every service without `depends_on`.
    pub peers: Vec<Vec<String>>,
}

impl Plan {
    pub fn named_of(&self, n: &str) -> &[(String, String)] {
        self.named
            .iter()
            .find(|(x, _)| x == n)
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn runs_of(&self, n: &str) -> &[String] {
        self.runs
            .iter()
            .find(|(x, _)| x == n)
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }

    /// The nodes of one cluster that `n` belongs to ([`Plan::peers`]).
    pub fn peers_of(&self, n: &str) -> Option<&[String]> {
        self.peers
            .iter()
            .find(|p| p.iter().any(|x| x == n))
            .map(|p| p.as_slice())
    }

    pub fn once_of(&self, n: &str) -> Option<&Once> {
        self.once.iter().find(|o| o.job == n)
    }
}

/// One text of a service that may name another service as a host: where it is (the
/// environment's key, `entrypoint` or `command`), the text, and whether the whole text may be a
/// host (the value of a key such as `DB_HOST`, the item after a flag such as `--host`).
struct Text {
    from: String,
    text: String,
    whole: bool,
}

/// The texts of a service that may name another service as a host: the environment's values,
/// the items of `entrypoint` and `command`, and the services of `links:`.
fn texts(s: &Y) -> Vec<Text> {
    let mut out = Vec::new();
    let mut put = |from: &str, text: String, whole: bool| {
        out.push(Text {
            from: from.to_string(),
            text,
            whole,
        })
    };
    let env = s.getn("environment");
    if env.is_map() {
        for (k, v) in env.map_items() {
            if !v.is_none() {
                let k = pstr(k);
                put(&k, pstr(v), host_key(&k));
            }
        }
    } else {
        for e in as_list(Some(env)) {
            let e = pstr(&e);
            if let Some((k, v)) = e.split_once('=') {
                put(k, v.to_string(), host_key(k));
            }
        }
    }
    for k in ["entrypoint", "command"] {
        match s.get(k) {
            Some(Y::Seq(a)) => {
                let mut flag = false;
                for x in a {
                    let x = pstr(x);
                    put(k, x.clone(), flag);
                    flag = x.starts_with('-') && host_key(&x);
                }
            }
            Some(Y::Str(t)) => put(k, t.clone(), false),
            _ => {}
        }
    }
    // Milestone 526 (tentative number): Compose's `links:` (`db`, `db:alias`) name the services
    // a service talks to, and Compose starts it after them as after depends_on
    for ln in as_list(s.get("links")) {
        let l = pstr(&ln);
        let target = l.split_once(':').map_or(l.as_str(), |(t, _)| t);
        put("links", target.to_string(), true);
    }
    out
}

/// The services (Compose names, in Compose order) that `s` names as a host, each with the first
/// words that name it, without the service itself.
pub fn named_by(n: &str, s: &Y, peers: &[(String, Vec<String>)]) -> Vec<(String, String)> {
    let ts = texts(s);
    let mut out = Vec::new();
    for (p, names) in peers {
        if p == n {
            continue;
        }
        if let Some(t) = ts
            .iter()
            .find(|t| names.iter().any(|nm| names_host(&t.text, nm, t.whole)))
        {
            out.push((p.clone(), t.from.clone()));
        }
    }
    out
}

/// The word of a service's name that says it does its work once, if it has one.
pub fn once_word(n: &str) -> Option<String> {
    n.split(['-', '_', '.']).find_map(|part| {
        let p = part.to_ascii_lowercase();
        ONCE_WORDS
            .iter()
            .any(|w| p == *w || (w.len() >= 4 && p.starts_with(w)))
            .then_some(p)
    })
}

/// The named volumes of a service (their Compose names).
pub fn volumes(s: &Y) -> Vec<String> {
    as_list(s.get("volumes"))
        .iter()
        .filter_map(|v| {
            if v.is_map() {
                (pstr(v.get("type").unwrap_or(&Y::s("volume"))) == "volume")
                    .then(|| pstr(v.getn("source")))
                    .filter(|x| !x.is_empty() && x != "None")
            } else {
                let vs = pstr(v);
                let (src, _) = vs.split_once(':')?;
                (!src.is_empty() && !src.starts_with(['.', '/', '~'])).then(|| src.to_string())
            }
        })
        .collect()
}

/// Whether the Compose restart policy lets a process end for good: not `always` or
/// `unless-stopped` (`deploy.restart_policy.condition: any` is `always`).
fn may_end(s: &Y) -> bool {
    let rp = s.getn("deploy").getn("restart_policy");
    if rp.is_map() {
        return pstr(rp.get("condition").unwrap_or(&Y::s("any"))) != "any";
    }
    !matches!(
        s.get("restart").map(pstr).as_deref(),
        Some("always" | "unless-stopped")
    )
}

/// The services that `s` waits for in its `depends_on` (Compose names).
fn depends(s: &Y) -> Vec<String> {
    let d = s.getn("depends_on");
    match d {
        Y::Seq(a) => a.iter().map(pstr).collect(),
        Y::Map(m) => m.iter().map(|(k, _)| pstr(k)).collect(),
        _ => Vec::new(),
    }
}

/// Whether `to` is reachable from `from` over `edges`.
fn reaches(edges: &[(String, String)], from: &str, to: &str) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    let mut todo = vec![from];
    while let Some(x) = todo.pop() {
        if x == to {
            return true;
        }
        if seen.contains(&x) {
            continue;
        }
        seen.push(x);
        todo.extend(
            edges
                .iter()
                .filter(|(a, _)| a == x)
                .map(|(_, b)| b.as_str()),
        );
    }
    false
}

/// Add the edge `a` -> `b` (a starts after b) unless it closes a cycle.
fn add(edges: &mut Vec<(String, String)>, a: &str, b: &str) -> bool {
    if a == b || reaches(edges, b, a) {
        return false;
    }
    if !edges.iter().any(|(x, y)| x == a && y == b) {
        edges.push((a.to_string(), b.to_string()));
    }
    true
}

/// The plan for the services `order` (Compose names) of the Compose file's `services:` `raw`,
/// where `jobs` are the services that another one waits for with
/// `service_completed_successfully` (already jobs).
pub fn plan(order: &[String], raw: &Y, jobs: &[String]) -> Plan {
    let svc = |n: &str| raw.getn(n).clone();
    let peers: Vec<(String, Vec<String>)> = order
        .iter()
        .map(|n| (n.clone(), crate::ports::names_of(n, &svc(n))))
        .collect();
    let named: Vec<(String, Vec<(String, String)>)> = order
        .iter()
        .map(|n| (n.clone(), named_by(n, &svc(n), &peers)))
        .collect();
    let named_of = |n: &str| -> Vec<String> {
        named
            .iter()
            .find(|(x, _)| x == n)
            .map(|(_, v)| v.iter().map(|(t, _)| t.clone()).collect())
            .unwrap_or_default()
    };
    // the one-shot containers
    let mut once: Vec<Once> = Vec::new();
    for n in order {
        let s = svc(n);
        if jobs.contains(n) || !s.is_map() {
            continue;
        }
        let waited = order.iter().any(|o| depends(&svc(o)).contains(n));
        let is_named = order.iter().any(|o| o != n && named_of(o).contains(n));
        let server = ["ports", "expose", "healthcheck"]
            .iter()
            .any(|k| s.get(k).is_some_and(|v| !v.is_none()));
        let Some(word) = once_word(n) else { continue };
        if waited || is_named || server || !may_end(&s) {
            continue;
        }
        let restart = match s.get("restart").map(pstr) {
            Some(r) => format!("restart: {r}"),
            None => "no restart policy".into(),
        };
        once.push(Once {
            job: n.clone(),
            why: format!(
                "its name says it works once ({word}), {restart}, no port or healthcheck, and no service waits for it or names it"
            ),
            ..Default::default()
        });
    }
    let is_once = |n: &str, once: &[Once]| once.iter().any(|o| o.job == n);
    let servers: Vec<String> = order
        .iter()
        .filter(|n| !jobs.contains(n) && !is_once(n, &once))
        .cloned()
        .collect();
    // services of one image are peers (the nodes of a cluster, which name each other in their
    // join lists): no order between them is read from their words
    let image = |n: &str| match svc(n).get("image").filter(|v| v.truthy()) {
        Some(i) => pstr(i),
        None => format!("build:{n}"),
    };
    let peer = |a: &str, b: &str| image(a) == image(b);
    let mut edges: Vec<(String, String)> = Vec::new();
    for n in order {
        for d in depends(&svc(n)) {
            if order.contains(&d) {
                add(&mut edges, n, &d);
            }
        }
    }
    let mut runs: Vec<(String, Vec<String>)> = Vec::new();
    for o in once.iter_mut() {
        let j = o.job.clone();
        let s = svc(&j);
        o.needs = named_of(&j)
            .into_iter()
            .filter(|t| servers.contains(t))
            .collect();
        let candidates: Vec<String> = if !o.needs.is_empty() {
            servers
                .iter()
                .filter(|x| {
                    !o.needs.contains(x)
                        && !o.needs.iter().any(|t| peer(x, t))
                        && named_of(x).iter().any(|t| o.needs.contains(t))
                })
                .cloned()
                .collect()
        } else {
            let vs = volumes(&s);
            servers
                .iter()
                .filter(|x| volumes(&svc(x)).iter().any(|v| vs.contains(v)))
                .cloned()
                .collect()
        };
        // the job waits for what it names (an edge that closes a cycle is left out)
        o.needs.retain(|t| add(&mut edges, &j, t));
        for r in candidates {
            if add(&mut edges, &r, &j) {
                o.runners.push(r.clone());
                match runs.iter_mut().find(|(x, _)| *x == r) {
                    Some((_, v)) => v.push(j.clone()),
                    None => runs.push((r, vec![j.clone()])),
                }
            }
        }
        o.where_ = where_words(o, &|n| n.to_string());
    }
    // the services a service without depends_on names
    let mut kept: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for (n, ts) in &named {
        let s = svc(n);
        if jobs.contains(n) || is_once(n, &once) || s.has("depends_on") {
            continue;
        }
        let mut k = Vec::new();
        for (t, w) in ts {
            if servers.contains(t) && !peer(n, t) && add(&mut edges, n, t) {
                k.push((t.clone(), w.clone()));
            }
        }
        if !k.is_empty() {
            kept.push((n.clone(), k));
        }
    }
    // Milestone 556 (tentative number): the nodes of one cluster, by the words that name a
    // peer (in either direction), among the servers of one image without depends_on
    let free: Vec<&String> = servers
        .iter()
        .filter(|n| !svc(n).has("depends_on"))
        .collect();
    let mut peers: Vec<Vec<String>> = Vec::new();
    for n in &free {
        if peers.iter().any(|p| p.contains(n)) {
            continue;
        }
        let mut set: Vec<String> = vec![(*n).clone()];
        let mut i = 0;
        while i < set.len() {
            let x = set[i].clone();
            for y in &free {
                if set.contains(y) || !peer(x.as_str(), y.as_str()) {
                    continue;
                }
                if named_of(x.as_str()).contains(y) || named_of(y.as_str()).contains(&x) {
                    set.push((*y).clone());
                }
            }
            i += 1;
        }
        if set.len() > 1 {
            set.sort_by_key(|x| order.iter().position(|o| o == x));
            peers.push(set);
        }
    }
    Plan {
        named: kept,
        runs,
        once,
        peers,
    }
}

/// `a`, `a and b`, `a, b and c`.
/// Where a one-shot job's command runs, in words, with each service named by `name` (Milestone
/// 558, tentative number: the import's messages name a service by its hydo name).
pub fn where_words(o: &Once, name: &dyn Fn(&str) -> String) -> String {
    let runners: Vec<String> = o.runners.iter().map(|r| name(r)).collect();
    let needs: Vec<String> = o.needs.iter().map(|r| name(r)).collect();
    if runners.is_empty() {
        "once in provision: (after every service is ready, before the snapshot every schedule starts from)".into()
    } else if !needs.is_empty() {
        format!(
            "in the setup: of {} (which names {}, as this job does), after {} is ready",
            and_words(&runners),
            and_words(&needs),
            and_words(&needs)
        )
    } else {
        format!(
            "in the setup: of {} (which shares a volume with it), before {} starts",
            and_words(&runners),
            and_words(&runners)
        )
    }
}

pub fn and_words(v: &[String]) -> String {
    match v.len() {
        0 => String::new(),
        1 => v[0].clone(),
        n => format!("{} and {}", v[..n - 1].join(", "), v[n - 1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_in_words() {
        let h = |t: &str, n: &str| names_host(t, n, false);
        assert!(h(
            "mongodb://mongodb:27017/rocketchat?replicaSet=rs0",
            "mongodb"
        ));
        assert!(h("monolith+nats://nats:4222", "nats"));
        assert!(!h("monolith+nats://other:4222", "nats"));
        assert!(names_host("db", "db", true));
        assert!(!h("db", "db"));
        assert!(h("--host=db", "db"));
        assert!(h("agent -retry-join=db -bind 0.0.0.0", "db"));
        assert!(!h("--db-name=wordpress", "wordpress"));
        assert!(h("postgres://u:p@db/app", "db"));
        assert!(h("db:5432", "db"));
        assert!(!h("redis-server --appendonly yes", "redis"));
        assert!(!h("the db is ready", "db"));
        assert!(!h("db.example.com:5432", "db"));
        assert!(!h("run -c /etc/symbolicator/config.yml", "symbolicator"));
        assert!(h("http://symbolicator/health", "symbolicator"));
        assert!(!h("mongodb://other:27017", "mongodb"));
    }

    #[test]
    fn whole_values_of_host_keys() {
        let s = crate::yaml::safe_load(
            "environment:\n  MYSQL_DATABASE: wordpress\n  MYSQL_HOST: db\ncommand: [agent, --retry-join, c1, -data-dir, c2]\n",
        )
        .unwrap();
        let peers: Vec<(String, Vec<String>)> = ["wordpress", "db", "c1", "c2"]
            .iter()
            .map(|n| (n.to_string(), vec![n.to_string()]))
            .collect();
        let got: Vec<String> = named_by("x", &s, &peers)
            .into_iter()
            .map(|(p, w)| format!("{p} {w}"))
            .collect();
        assert_eq!(got, ["db MYSQL_HOST", "c1 command"]);
    }

    /// Milestone 526 (tentative number): Compose's `links:` name the services they link to.
    #[test]
    fn links_name_their_services() {
        let s = crate::yaml::safe_load("links: [db, \"cache:redis\"]\n").unwrap();
        let peers: Vec<(String, Vec<String>)> = ["app", "db", "cache", "other"]
            .iter()
            .map(|n| (n.to_string(), vec![n.to_string()]))
            .collect();
        let got: Vec<String> = named_by("app", &s, &peers)
            .into_iter()
            .map(|(p, w)| format!("{p} {w}"))
            .collect();
        assert_eq!(got, ["db links", "cache links"]);
    }

    #[test]
    fn once_words() {
        assert_eq!(once_word("mongodb-init-container").as_deref(), Some("init"));
        assert_eq!(
            once_word("mongodb-fix-permission-container").as_deref(),
            Some("fix")
        );
        assert_eq!(once_word("createbuckets").as_deref(), Some("createbuckets"));
        assert_eq!(once_word("db_migrations").as_deref(), Some("migrations"));
        assert_eq!(once_word("worker"), None);
        assert_eq!(once_word("prefix"), None);
    }

    /// Milestone 556 (tentative number): the nodes of one cluster are the services of one image
    /// without depends_on that name each other (Dkron's three servers of bug campaign Z); a
    /// service of another image, or one with depends_on, is none of them.
    #[test]
    fn the_nodes_of_one_cluster() {
        let raw = crate::yaml::safe_load(
            "s1: {image: 'dkron/dkron:4.2.1', command: 'agent --server --retry-join=s2:8946 --retry-join=s3:8946'}\n\
             s2: {image: 'dkron/dkron:4.2.1', command: 'agent --server --retry-join=s1:8946'}\n\
             s3: {image: 'dkron/dkron:4.2.1', command: 'agent --server --retry-join=s1:8946'}\n\
             rcv: {image: 'alpine:3.20', command: 'rcv s1'}\n\
             w1: {image: 'app:1', command: 'work'}\n\
             w2: {image: 'app:1', command: 'work --peer w1', depends_on: [w1]}\n",
        )
        .unwrap();
        let order: Vec<String> = ["s1", "s2", "s3", "rcv", "w1", "w2"]
            .iter()
            .map(|x| x.to_string())
            .collect();
        let p = plan(&order, &raw, &[]);
        assert_eq!(p.peers, [vec!["s1", "s2", "s3"]]);
        assert_eq!(
            p.peers_of("s2"),
            Some(&["s1".to_string(), "s2".into(), "s3".into()][..])
        );
        assert_eq!(p.peers_of("rcv"), None);
    }
}
