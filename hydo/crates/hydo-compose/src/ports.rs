//! Milestone 407: the port of a service without `ports:` or `expose:`, from what the Compose
//! project says about it, before the image's first `EXPOSE`.
//!
//! Ten onboardings got a wrong `port:` and a TCP readiness check that never passed, because the
//! import took the first port of the image's `EXPOSE` (Milestone 367 made that a warning). The
//! RocketMQ brokers got 9876, the NameServer's port, and the brokers listen on 10911. The
//! ClickHouse Keepers got 2181 and listen on 9181, and CockroachDB's second and third nodes got
//! 8080, the DB Console. The project names the right port in these places, in this order:
//!
//! 1. a port that a service of the same image publishes first in its `ports:`, when this
//!    service's own words name it too (CockroachDB's first node publishes 26257, and the other
//!    nodes' `--sql-addr=0.0.0.0:26257` names it);
//! 2. the other services' words: `<this service's name or address>:<port>`, the address the
//!    other services use to reach it (Hatchet's workers name `hatchet-engine-1:7070`);
//! 3. the service's own words, among the ports of the image's `EXPOSE`: its command, its
//!    environment, and the files of its bind mounts that it reads (a file mounted on its own, or
//!    a file of a mounted folder that its command or such a file names: RocketMQ's
//!    `start-broker.sh` names `broker.conf`, which has `listenPort = 10911`). Of several, the
//!    first of `EXPOSE`;
//! 4. the service's healthcheck (the Compose file's, else the image's `HEALTHCHECK`): a port of
//!    the local host or of the service's own name, or a port of the image's `EXPOSE`. It comes
//!    last, because a healthcheck often asks a port for health or metrics only (NATS's 8222).
//!
//! A port of another host (`10.89.0.10:9876` in a broker's file is the NameServer's) counts for
//! that host only. Only what none of the four gives keeps the first port of `EXPOSE`, with the
//! warning of Milestone 367.

use crate::pyval::{as_list, pstr, Y};
use regex::Regex;
use std::sync::OnceLock;

/// The most bytes read of one bind-mounted file, and the most files read for one service.
const FILE_MAX: u64 = 256 << 10;
const FILES_MAX: usize = 16;

/// One piece of text that a service's words come from, and where it came from (for the comment).
#[derive(Clone, Debug)]
pub struct Text {
    pub from: String,
    pub text: String,
}

/// What the import knows of one Compose service for the ports of the others: its names (the
/// service's name, `container_name`, `hostname`, network aliases and the Compose file's
/// `ipv4_address`), its image, the first port of its `ports:`, and its words.
#[derive(Clone, Debug)]
pub struct Peer {
    pub compose: String,
    pub names: Vec<String>,
    pub image: String,
    pub first_port: Option<i128>,
    /// What it runs: its `entrypoint` and the first word of its `command` ([`runs`]).
    pub runs: String,
    pub words: Vec<Text>,
}

/// What a Compose service runs, to tell services of one image that run one program (the nodes
/// of a cluster) from those that run another (Lago's worker beside its API): its `entrypoint`
/// and the first word of its `command`.
pub fn runs(s: &Y) -> String {
    let first = match s.get("command") {
        Some(Y::Seq(a)) => a.first().map(pstr).unwrap_or_default(),
        Some(Y::Str(c)) => c.split_whitespace().next().unwrap_or("").to_string(),
        _ => String::new(),
    };
    format!(
        "{} | {first}",
        s.get("entrypoint").map(flat).unwrap_or_default()
    )
}

/// The names of a Compose service as other services' words name it.
pub fn names_of(n: &str, s: &Y) -> Vec<String> {
    let mut out = vec![n.to_string()];
    for k in ["container_name", "hostname"] {
        if let Some(v) = s.get(k).filter(|x| x.truthy()) {
            out.push(pstr(v));
        }
    }
    if let Some(nets) = s.get("networks").filter(|x| x.is_map()) {
        for (_, nd) in nets.map_items() {
            if nd.is_map() {
                out.extend(as_list(nd.get("aliases")).iter().map(pstr));
                for k in ["ipv4_address", "ipv6_address"] {
                    if let Some(ip) = nd.get(k).filter(|x| x.truthy()) {
                        out.push(pstr(ip));
                    }
                }
            }
        }
    }
    out.dedup();
    out
}

/// The first container port of `ports:` or `expose:`, read as [`crate`]'s `container_ports`
/// reads it, without its warnings.
pub fn first_port(s: &Y) -> Option<i128> {
    for p in as_list(s.get("ports")) {
        let t = if p.is_map() {
            pstr(p.getn("target"))
        } else {
            let mut st = pstr(&p);
            if let Some(i) = st.rfind('/') {
                st.truncate(i);
            }
            st.rsplit(':').next().unwrap_or("").to_string()
        };
        if let Some(x) = t.split('-').next().and_then(|x| x.trim().parse().ok()) {
            return Some(x);
        }
    }
    for p in as_list(s.get("expose")) {
        let ps = pstr(&p);
        let h = ps.split('/').next().unwrap_or("");
        if let Some(x) = h.split('-').next().and_then(|x| x.trim().parse().ok()) {
            return Some(x);
        }
    }
    None
}

/// A value's words as one line: a list's items joined by spaces, a mapping's `k=v` pairs.
pub fn flat(v: &Y) -> String {
    match v {
        Y::Seq(a) => a.iter().map(flat).collect::<Vec<_>>().join(" "),
        Y::Map(m) => m
            .iter()
            .map(|(k, v)| format!("{}={}", pstr(k), flat(v)))
            .collect::<Vec<_>>()
            .join(" "),
        Y::Null => String::new(),
        o => pstr(o),
    }
}

/// The bind mounts of a Compose service as (target in the container, source on this machine).
fn binds(s: &Y, cdir: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for v in as_list(s.get("volumes")) {
        let (src, dst) = if v.is_map() {
            if pstr(v.get("type").unwrap_or(&Y::s("volume"))) != "bind" {
                continue;
            }
            (pstr(v.getn("source")), pstr(v.getn("target")))
        } else {
            let vs = pstr(&v);
            let parts: Vec<&str> = vs.split(':').collect();
            if parts.len() < 2 || !parts[0].starts_with(['.', '/']) {
                continue;
            }
            (parts[0].to_string(), parts[1].to_string())
        };
        if !dst.starts_with('/') || src.is_empty() {
            continue;
        }
        let host = if src.starts_with('/') {
            src
        } else {
            format!("{}/{}", cdir.trim_end_matches('/'), src)
        };
        let dst = hydo_manifest::py::normpath(&dst);
        out.push((dst, hydo_manifest::py::normpath(&host)));
    }
    out
}

/// A text file of at most [`FILE_MAX`] bytes, or None (a folder, a binary file, a large file).
fn small_text(p: &str) -> Option<String> {
    let md = std::fs::metadata(p).ok()?;
    if !md.is_file() || md.len() > FILE_MAX {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    if b.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&b).into_owned())
}

/// A path's name relative to the Compose file's folder, for the comment.
fn shown(host: &str, cdir: &str) -> String {
    let d = format!("{}/", cdir.trim_end_matches('/'));
    host.strip_prefix(&d).unwrap_or(host).to_string()
}

/// The words of a Compose service: its `entrypoint`, `command`, `environment` and
/// `healthcheck`, then the files of its bind mounts that it reads ([`crate::ports`]).
pub fn words_of(n: &str, s: &Y, cdir: &str) -> Vec<Text> {
    let mut out = Vec::new();
    for k in ["entrypoint", "command", "environment", "healthcheck"] {
        if let Some(v) = s.get(k).filter(|v| !v.is_none()) {
            out.push(Text {
                from: format!("{n}'s {k}"),
                text: flat(v),
            });
        }
    }
    files(&mut out, &binds(s, cdir), cdir);
    out
}

/// Add the bind-mounted files that the texts so far name, and every file mounted on its own.
fn files(out: &mut Vec<Text>, binds: &[(String, String)], cdir: &str) {
    static PATH: OnceLock<Regex> = OnceLock::new();
    let path = PATH.get_or_init(|| Regex::new(r"/[A-Za-z0-9_.\-]+(/[A-Za-z0-9_.\-]+)*").unwrap());
    let mut read: Vec<String> = Vec::new();
    let mut todo: Vec<String> = binds
        .iter()
        .filter(|(_, h)| std::path::Path::new(h).is_file())
        .map(|(_, h)| h.clone())
        .collect();
    let mut at = 0;
    loop {
        // the paths that the texts read so far name, inside a bind mount
        while at < out.len() {
            let t = out[at].text.clone();
            at += 1;
            for m in path.find_iter(&t) {
                let p = hydo_manifest::py::normpath(m.as_str());
                for (dst, host) in binds {
                    let rest = if p == *dst {
                        Some("")
                    } else {
                        p.strip_prefix(&format!("{}/", dst.trim_end_matches('/')))
                    };
                    if let Some(rest) = rest {
                        let h = if rest.is_empty() {
                            host.clone()
                        } else {
                            format!("{host}/{rest}")
                        };
                        if !todo.contains(&h) && !read.contains(&h) {
                            todo.push(h);
                        }
                    }
                }
            }
        }
        if todo.is_empty() || read.len() >= FILES_MAX {
            break;
        }
        let h = todo.remove(0);
        read.push(h.clone());
        if let Some(text) = small_text(&h) {
            out.push(Text {
                from: shown(&h, cdir),
                text,
            });
        }
    }
}

/// How a text names a port ([`mentions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number alone: `listenPort = 10911`, `<tcp_port>9181</tcp_port>`, `-p 9181`.
    Bare,
    /// A port of the local host: `0.0.0.0:26257`, `localhost:8080`, `[::]:80`.
    Local,
    /// A port of a host that `own` names: `ch1:9000`.
    Named,
}

/// The ports a text names for a host that `own` names, or for the local host. A bare number (`listenPort = 10911`, `<tcp_port>9181</tcp_port>`) is
/// not qualified; `0.0.0.0:26257`, `localhost:8080` and `[::]:80` are local; `ch1:9000` is
/// qualified when `ch1` is in `own`. A number in a word (`64MiB`), a version or an address
/// (`10.89.0.11`), and a port of another host count for nothing.
pub fn mentions(text: &str, own: &[String]) -> Vec<(i128, Kind)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let st = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let prev = if st > 0 { b[st - 1] } else { b' ' };
        let next = b.get(i).copied().unwrap_or(b' ');
        if prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b'.' | b'-' | b'$') {
            continue;
        }
        if next.is_ascii_alphanumeric() || next == b'_' {
            continue;
        }
        if next == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        let Ok(port) = text[st..i].parse::<i128>() else {
            continue;
        };
        if !(1..=65535).contains(&port) || i - st < 2 {
            continue;
        }
        if prev != b':' {
            out.push((port, Kind::Bare));
            continue;
        }
        // host:port
        let head = &text[..st - 1];
        let host = if let Some(h) = head.strip_suffix(']') {
            h.rsplit('[').next().unwrap_or("").to_string()
        } else {
            let k = head
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')))
                .map(|k| k + 1)
                .unwrap_or(0);
            head[k..].to_string()
        };
        let local = matches!(
            host.as_str(),
            "" | "0.0.0.0" | "localhost" | "127.0.0.1" | "::" | "::1" | "*"
        );
        if local {
            out.push((port, Kind::Local));
        } else if own.contains(&host) {
            out.push((port, Kind::Named));
        }
    }
    out
}

/// Where a service's port came from (Milestone 407), for the manifest's comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub port: i128,
    pub why: String,
}

/// The port of a service without `ports:` ([`crate::ports`]): `n` is its Compose name, `names`
/// its names, `exposed` the image's `EXPOSE` (sorted), `health` its healthcheck's words (the
/// Compose file's or the image's), `own` its words with the image's entrypoint and command,
/// `image` and `runs` its image and what it runs ([`runs`]), and `peers` every service of the
/// Compose file. None: the project names no port of it.
#[allow(clippy::too_many_arguments)]
pub fn find(
    n: &str,
    names: &[String],
    exposed: &[i128],
    health: &str,
    own: &[Text],
    image: &str,
    runs: &str,
    peers: &[Peer],
) -> Option<Found> {
    let list = |v: &[i128]| {
        v.iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    // every port that its own words name for itself, with where
    let mut mine: Vec<(i128, String)> = Vec::new();
    for t in own {
        for (p, _) in mentions(&t.text, names) {
            if !mine.iter().any(|c| c.0 == p) {
                mine.push((p, t.from.clone()));
            }
        }
    }
    // how the other services reach it: (port, times named, where first)
    let mut by: Vec<(i128, usize, String)> = Vec::new();
    for peer in peers.iter().filter(|p| p.compose != n) {
        for t in &peer.words {
            for (p, kind) in mentions(&t.text, names) {
                if kind != Kind::Named {
                    continue;
                }
                match by.iter_mut().find(|x| x.0 == p) {
                    Some(x) => x.1 += 1,
                    None => by.push((p, 1, t.from.clone())),
                }
            }
        }
    }
    // 1. the port that a service of the same image and program publishes first, when this one's
    // words or the others' name it
    let sibling = peers
        .iter()
        .filter(|p| p.compose != n && p.image == image && p.runs == runs)
        .filter_map(|p| p.first_port.map(|f| (f, p.compose.clone())))
        .find_map(|(f, by_)| {
            mine.iter()
                .find(|c| c.0 == f)
                .map(|c| c.1.clone())
                .or_else(|| by.iter().find(|x| x.0 == f).map(|x| x.2.clone()))
                .map(|from| (f, by_, from))
        });
    if let Some((f, by, from)) = sibling {
        return Some(Found {
            port: f,
            why: format!(
                "the port that {by}, a service of the same image, publishes first, and that \
                 {from} names"
            ),
        });
    }
    // 2. how the other services reach it
    if !by.is_empty() {
        // the port named most often; of a tie, one of EXPOSE, then the first named
        let best = by
            .iter()
            .enumerate()
            .max_by_key(|(i, x)| (x.1, exposed.contains(&x.0), usize::MAX - i))
            .map(|(_, x)| x.clone())
            .expect("not empty");
        return Some(Found {
            port: best.0,
            why: format!(
                "the port other services reach it on ({}: {n}:{})",
                best.2, best.0
            ),
        });
    }
    // 3. its own words, among the image's EXPOSE
    if let Some(first) = exposed
        .iter()
        .find_map(|e| mine.iter().find(|c| c.0 == *e))
        .cloned()
    {
        let more: Vec<i128> = exposed
            .iter()
            .copied()
            .filter(|e| *e != first.0 && mine.iter().any(|c| c.0 == *e))
            .collect();
        return Some(Found {
            port: first.0,
            why: format!(
                "the port of the image's EXPOSE ({}) that {} names{}",
                list(exposed),
                first.1,
                if more.is_empty() {
                    String::new()
                } else {
                    format!(" (it also names {})", list(&more))
                }
            ),
        });
    }
    // 4. the healthcheck: often a port for health or metrics only, so it comes last
    for (p, kind) in mentions(health, names) {
        if kind != Kind::Bare || exposed.contains(&p) || health_local(health, p) {
            return Some(Found {
                port: p,
                why: "the port its healthcheck asks".into(),
            });
        }
    }
    None
}

/// A healthcheck's bare number counts as a port only when a port option comes before it
/// (`-p 6380`, `--port 9181`, `nc -z localhost 9181`): its other numbers are timeouts and counts.
fn health_local(health: &str, p: i128) -> bool {
    let w: Vec<&str> = health.split_whitespace().collect();
    w.windows(2).any(|x| {
        x[1].trim_matches(|c: char| !c.is_ascii_digit()) == p.to_string()
            && matches!(
                x[0],
                "-p" | "--port" | "-P" | "localhost" | "127.0.0.1" | "0.0.0.0" | "::1"
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn mentions_count_local_and_own_hosts_only() {
        let o = own(&["roach2", "10.89.0.12"]);
        let m = mentions(
            "start --advertise-addr=10.89.0.12:26357 --listen-addr=0.0.0.0:26357 \
             --sql-addr=0.0.0.0:26257 --join=10.89.0.11:26357,10.89.0.12:26357 --cache=64MiB",
            &o,
        );
        use Kind::*;
        assert_eq!(
            m,
            [
                (26357, Named),
                (26357, Local),
                (26257, Local),
                (26357, Named)
            ]
        );
        let m = mentions(
            "listenPort = 10911\nnamesrvAddr = 10.89.0.10:9876\n# 60,000 ms",
            &own(&["broker0", "10.89.0.11"]),
        );
        assert_eq!(m, [(10911, Bare), (60, Bare)]);
        let m = mentions("<tcp_port>9181</tcp_port> [::]:8080 v1.2.3 -Xmx256m", &[]);
        assert_eq!(m, [(9181, Bare), (8080, Local)]);
    }

    #[test]
    fn a_sibling_then_the_peers_then_the_own_words_then_the_healthcheck() {
        let t = |from: &str, text: &str| Text {
            from: from.into(),
            text: text.into(),
        };
        let peer = |n: &str, img: &str, fp: Option<i128>, runs: &str, words: Vec<Text>| Peer {
            compose: n.into(),
            names: vec![n.into()],
            image: img.into(),
            first_port: fp,
            runs: runs.into(),
            words,
        };
        // (service, its names, EXPOSE, healthcheck, own words, image, what it runs, peers)
        let port = |n: &str,
                    names: &[&str],
                    exposed: &[i128],
                    health: &str,
                    w: &[Text],
                    img: &str,
                    runs: &str,
                    peers: &[Peer]| {
            find(n, &own(names), exposed, health, w, img, runs, peers).map(|f| f.port)
        };
        // RocketMQ: the broker's file names its port and the NameServer's address; the
        // NameServer, of the same image, runs another program
        let w = vec![t(
            "config/broker.conf",
            "listenPort = 10911\nnamesrvAddr = 10.89.0.10:9876",
        )];
        let peers = vec![peer("namesrv", "rmq", Some(9876), "sh -c | ", vec![])];
        let rmq = [9876, 10909, 10911, 10912];
        let names = ["broker0", "10.89.0.11"];
        let got = port("broker0", &names, &rmq, "", &w, "rmq", "sh | ", &peers);
        assert_eq!(got, Some(10911));
        // a healthcheck's port counts when nothing else names one; its timeout does not
        let hc = "CMD curl -m 5 -f http://localhost:7070/health";
        assert_eq!(
            port("a", &["a"], &[8080], hc, &[], "x", "", &[]),
            Some(7070)
        );
        let hc = "wget -T 5 -q -O- /";
        assert_eq!(port("a", &["a"], &[8080], hc, &[], "x", "", &[]), None);
        // the other services reach it on 7070
        let peers = vec![peer(
            "worker",
            "w",
            None,
            "",
            vec![t("worker's environment", "HOST_PORT=engine:7070")],
        )];
        let w = vec![t("engine's environment", "SERVER_PORT=8080")];
        assert_eq!(
            port("engine", &["engine"], &[8080], "", &w, "e", "", &peers),
            Some(7070)
        );
        // two EXPOSE ports named: the one a node of the same image and program publishes first
        let w = vec![t("x", "--sql-addr=0.0.0.0:26257 --http-addr=0.0.0.0:8080")];
        let peers = vec![peer("roach1", "crdb", Some(26257), " | start", vec![])];
        let c = [8080, 26257];
        let got = port(
            "roach2",
            &["roach2"],
            &c,
            "",
            &w,
            "crdb",
            " | start",
            &peers,
        );
        assert_eq!(got, Some(26257));
        assert_eq!(
            port("roach2", &["roach2"], &c, "", &w, "crdb", " | start", &[]),
            Some(8080)
        );
        // Lago's worker runs another program of the API's image: the API's port is not its own
        let w = vec![t(
            "api-worker's environment",
            "LAGO_API_URL=http://localhost:3000",
        )];
        let peers = vec![peer(
            "api",
            "lago",
            Some(3000),
            " | ./scripts/start.api.sh",
            vec![],
        )];
        let runs = " | ./scripts/start.worker.sh";
        assert_eq!(
            port(
                "api-worker",
                &["api-worker"],
                &[],
                "",
                &w,
                "lago",
                runs,
                &peers
            ),
            None
        );
    }
}
