//! Warnings that `hydo build --check` gives about image services before anything is unpacked
//! (Milestone 424). Each names a trap that the Immich and Paperless-ngx onboardings (Milestone
//! 423) met only at a run: a top-level `env:` that the image services do not see, no `/dev/shm`
//! of their own, an image that writes to its read-only root, and a PostgreSQL storage smaller
//! than its write-ahead log may grow. They read only the manifest and each image's
//! configuration, so they change nothing that a build writes.

use crate::oci::{has_dev_shm, OciService, DEV_SHM_SIZE};
use serde_json::Value;

/// The folders that every image service's root binds from the guest (writable there).
const GUEST_BINDS: &[&str] = &["/proc", "/sys", "/dev", "/tmp", "/data"];

/// Every warning of this module, in a fixed order.
pub fn warnings(oci: &[OciService], m: &Value, epoch: u64) -> Vec<String> {
    let mut out = env_warnings(oci, m);
    out.extend(dev_shm_warnings(oci, epoch));
    out.extend(read_only_root_warnings(oci));
    out.extend(wal_warnings(oci, m));
    out.extend(pid1_warnings(oci));
    out.extend(ready_chpst_warnings(m, epoch));
    out.extend(low_port_warnings(oci, m, epoch));
    out
}

/// Whether a service's `user:` (or its image's `User`) is a user that is not root.
fn not_root(user: &str) -> bool {
    let u = user.split(':').next().unwrap_or("").trim();
    !u.is_empty() && u != "root" && u != "0"
}

/// Image services that run as a user that is not root and whose `port:` is below 1024, while
/// the guest keeps the kernel's `net.ipv4.ip_unprivileged_port_start` of 1024 (Milestone 512,
/// tentative number): `guest.container_sysctls` is false, or absent before the fingerprint epoch
/// 10 ([`hydo_image::EpochDefaults::container_sysctls`]), and the service's own `sysctls:` do
/// not set it. Docker sets it to 0 in every container, so the program listens there under
/// Docker and stops with `bind: permission denied` in the guest (LinkAce's Caddy as www-data on
/// port 80).
pub fn low_port_warnings(oci: &[OciService], m: &Value, epoch: u64) -> Vec<String> {
    let on = m
        .get("guest")
        .and_then(|g| g.get("container_sysctls"))
        .and_then(Value::as_bool)
        .unwrap_or(hydo_image::defaults(epoch, "x86_64").container_sysctls);
    if on {
        return Vec::new();
    }
    let svcs = m.get("services").and_then(Value::as_array);
    let mut out = Vec::new();
    for o in oci
        .iter()
        .filter(|o| o.version.is_none() && not_root(&o.user))
    {
        let Some(s) = svcs.and_then(|a| {
            a.iter()
                .find(|s| s.get("name").and_then(Value::as_str) == Some(o.service.as_str()))
        }) else {
            continue;
        };
        let port = match s.get("port") {
            Some(Value::Number(n)) => n.as_u64(),
            Some(Value::String(t)) => t.trim().parse().ok(),
            _ => None,
        };
        let Some(port) = port.filter(|p| *p > 0 && *p < 1024) else {
            continue;
        };
        let own = s
            .get("sysctls")
            .and_then(|x| hydo_manifest::sysctls::parse(x).ok())
            .is_some_and(|l| {
                l.iter()
                    .any(|x| x.name == "net.ipv4.ip_unprivileged_port_start")
            });
        if own {
            continue;
        }
        out.push(format!(
            "services: {}: it runs as the user {} and listens on port {port}, below 1024, which \
             the guest kernel keeps for root (net.ipv4.ip_unprivileged_port_start=1024). Docker \
             sets it to 0 in every container, so the program would stop with `bind: permission \
             denied`. Give the system `guest: {{container_sysctls: true}}`, which sets Docker's \
             value in every service's network (the default from the fingerprint epoch 10)",
            o.svc, o.user
        ));
    }
    out
}

/// The words `[busybox] chpst -u <user>` that a readiness check `ready` puts right after
/// `hydo-oci <svc>` of its own service `svc`, as `hydo compose` of hydo 0.13.0 and before wrote
/// them for a service whose user is not root; None when it has none, or when the user is root.
pub fn ready_chpst(ready: &str, svc: &str) -> Option<String> {
    let w: Vec<&str> = ready
        .split_whitespace()
        .map(|t| t.trim_matches(|c| c == '\'' || c == '"'))
        .collect();
    for (i, tok) in w.iter().enumerate() {
        if *tok != "hydo-oci" && !tok.ends_with("/hydo-oci") {
            continue;
        }
        if w.get(i + 1) != Some(&svc) {
            continue;
        }
        let mut j = i + 2;
        let start = j;
        if w.get(j)
            .is_some_and(|t| *t == "busybox" || t.ends_with("/busybox"))
        {
            j += 1;
        }
        if w.get(j) != Some(&"chpst") || w.get(j + 1) != Some(&"-u") {
            continue;
        }
        let Some(user) = w.get(j + 2) else {
            continue;
        };
        if matches!(*user, "root" | "0" | "0:0") {
            continue;
        }
        return Some(w[start..j + 3].join(" "));
    }
    None
}

/// Milestone 472 (tentative number), hydo 0.13.1: a service whose readiness check starts its
/// own `hydo-oci` with `chpst -u <user>` while the check already runs as the service's user
/// (`guest.ready_as_user`, the default from the fingerprint epoch 8). busybox `chpst -u` run by
/// a user that is not root stops at `setgroups` with status 1, so the check fails in every run.
/// `hydo compose` of hydo 0.13.0 and before wrote these words; a manifest it imported keeps them.
pub fn ready_chpst_warnings(m: &Value, epoch: u64) -> Vec<String> {
    let on = m
        .get("guest")
        .and_then(|g| g.get("ready_as_user"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| hydo_image::defaults(epoch, "x86_64").ready_as_user);
    if !on {
        return Vec::new();
    }
    let services = m.get("services").and_then(Value::as_array);
    let mut out = Vec::new();
    for s in services.into_iter().flatten() {
        let name = s.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(ready) = s.get("ready").and_then(Value::as_str) else {
            continue;
        };
        if let Some(words) = ready_chpst(ready, name) {
            out.push(format!(
                "services: {name}: ready: runs `{words}` inside hydo-oci {name}, but the readiness \
                 check already runs as the service's user (guest.ready_as_user, the default from \
                 the fingerprint epoch 8), and chpst run by a user that is not root stops at \
                 setgroups with status 1: the check would fail in every run, and {name} would \
                 never be ready. Remove `{words}` from ready: (hydo compose of hydo 0.13.0 and \
                 before wrote it)"
            ));
        }
    }
    out
}

/// Milestone 482 (tentative number): a manifest whose own /etc/hosts (`root.text`, as `hydo
/// compose` writes it) does not name the guest's host name on `arch` ([`hydo_image::guest_hostname`]:
/// `hvm` on the Mac, `(none)` on hvx and KVM). Docker writes each container's host name into its
/// /etc/hosts, and a program that looks it up stops at its start without it: Kafka's broker, which
/// resolves `InetAddress.getLocalHost()` for a listener on 0.0.0.0, with
/// `java.net.UnknownHostException: hvm`. hydo never changes the manifest's own file.
pub fn hosts_own_name_warnings(m: &Value, arch: &str) -> Vec<String> {
    let Some(text) = m
        .get("root")
        .and_then(|r| r.get("text"))
        .and_then(|t| t.get("/etc/hosts"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    let name = hydo_image::guest_hostname(arch);
    if hydo_image::hosts_names(text, name) {
        return Vec::new();
    }
    vec![format!(
        "root.text's /etc/hosts does not name the guest's host name {name} ({arch}; `hvm` on the \
         Mac engine, `(none)` on hvx and KVM): a program that looks up its own host name stops \
         at its start, as Kafka's broker does with `java.net.UnknownHostException: {name}` for a \
         listener on 0.0.0.0 (Docker writes each container's host name into its /etc/hosts). Add \
         the line `{}` to root.text's /etc/hosts (`hydo compose` writes it since Milestone 482)",
        hydo_image::own_name_line_all().trim_end()
    )]
}

/// Milestone 488 (tentative number): with each service's own host name
/// ([`crate::shell::service_hostnames_on`]), a manifest whose own /etc/hosts (`root.text`) does not
/// name a service's host name at the service's address. The service would see a host name that
/// does not resolve, or resolves to another address, and a program that sends its peers its own
/// host name would send them a name that they cannot reach.
pub fn service_hostname_warnings(m: &Value) -> Vec<String> {
    let Some(text) = m
        .get("root")
        .and_then(|r| r.get("text"))
        .and_then(|t| t.get("/etc/hosts"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    if !crate::shell::service_hostnames_on(m) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for sv in m["services"].as_array().into_iter().flatten() {
        let addr = sv.get("addr").and_then(Value::as_str).unwrap_or_default();
        let hn = crate::shell::service_hostname(m, sv);
        let named = text.lines().any(|l| {
            let mut w = l.split('#').next().unwrap_or("").split_whitespace();
            w.next() == Some(addr) && w.any(|x| x == hn)
        });
        if !addr.is_empty() && !named {
            out.push(format!(
                "service {}: its host name {hn} is not named at its address {addr} in root.text's \
                 /etc/hosts: a program that sends its peers its own host name sends one they \
                 cannot reach. Add {hn} to the line `{addr} ...` (`hydo compose` writes it since \
                 Milestone 488)",
                sv.get("name").and_then(Value::as_str).unwrap_or_default()
            ));
        }
    }
    out
}

/// Whether the image service `o` starts s6-overlay (Milestone 443, tentative number): its
/// program is `/init`, s6-overlay's, or it is the image's own entrypoint and the image's `Env`
/// sets an `S6_` variable (the images of linuxserver.io set `S6_VERBOSITY` and others).
pub fn starts_s6_overlay(o: &OciService) -> bool {
    let first = o.final_cmd.split_whitespace().next().unwrap_or("");
    let first = first.trim_matches('\'');
    if first == "/init" {
        return true;
    }
    let cfg = o.img.config.get("config");
    let own = cfg
        .and_then(|c| c.get("Entrypoint"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        == Some(first);
    own && cfg
        .and_then(|c| c.get("Env"))
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter()
                .any(|e| e.as_str().is_some_and(|e| e.starts_with("S6_")))
        })
}

/// Image services that start s6-overlay's `/init` without `pid_namespace: true` (Milestone 443,
/// tentative number): `/init` stops with `s6-overlay-suexec: fatal: can only run as pid 1`.
pub fn pid1_warnings(oci: &[OciService]) -> Vec<String> {
    oci.iter()
        .filter(|o| !o.pid_namespace && starts_s6_overlay(o))
        .map(|o| {
            format!(
                "services: {}: its image starts s6-overlay's /init, which stops unless it is \
                 process 1 (`s6-overlay-suexec: fatal: can only run as pid 1`). Give the service \
                 `pid_namespace: true`, which starts it as process 1 of a PID namespace of its \
                 own, as Docker does",
                o.svc
            )
        })
        .collect()
}

/// The manifest's top-level `env:` reaches the workload, the checks and the services of the
/// guest's own root, not the image services (MANIFEST.md, "Services from a Docker/OCI image"): a
/// container sees only its own `environment:`. One warning that names the keys that some image
/// service lacks, and those services.
pub fn env_warnings(oci: &[OciService], m: &Value) -> Vec<String> {
    let Some(top) = m.get("env").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut keys: Vec<&str> = Vec::new();
    let mut svcs: Vec<&str> = Vec::new();
    for k in top.keys().filter(|k| !k.starts_with("HYDO_")) {
        let lacking: Vec<&str> = oci
            .iter()
            .filter(|o| o.version.is_none() && !o.env.iter().any(|(n, _)| n == k))
            .map(|o| o.svc.as_str())
            .collect();
        if lacking.is_empty() {
            continue;
        }
        keys.push(k);
        for s in lacking {
            if !svcs.contains(&s) {
                svcs.push(s);
            }
        }
    }
    if keys.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "env: {} reach{} the workload, the checks and the services of the guest's own root, but \
         not the image service{} {}: an image service sees only its own env: and its image's \
         Env, as a container does. If one of them needs a value, add it to that service's env:",
        keys.join(", "),
        if keys.len() == 1 { "es" } else { "" },
        if svcs.len() == 1 { "" } else { "s" },
        svcs.join(", ")
    )]
}

/// Image services without a mount on `/dev/shm`, while the launcher does not give one
/// ([`hydo_image::EpochDefaults::oci_dev_shm`]): one warning for all of them.
pub fn dev_shm_warnings(oci: &[OciService], epoch: u64) -> Vec<String> {
    if hydo_image::defaults(epoch, "x86_64").oci_dev_shm {
        return Vec::new();
    }
    let svcs: Vec<&str> = oci
        .iter()
        .filter(|o| o.version.is_none() && !has_dev_shm(&o.mounts))
        .map(|o| o.svc.as_str())
        .collect();
    if svcs.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "services: {} {} no /dev/shm of {} own, which Docker gives every container (a tmpfs of \
         64 MiB): a program that takes a lock or shared memory there (Celery's and Python's \
         multiprocessing, PostgreSQL) fails with a permission error. Add \
         `- {{tmpfs: true, dst: /dev/shm, size: {DEV_SHM_SIZE}}}` to the mounts: of each \
         service that needs one",
        svcs.join(", "),
        if svcs.len() == 1 { "has" } else { "have" },
        if svcs.len() == 1 { "its" } else { "their" },
    )]
}

/// Whether `path` is writable in the service's root: under a folder bound from the guest, under
/// one of its mounts, or anywhere with `writable: true` or `writable: overlay`.
fn covered(o: &OciService, path: &str) -> bool {
    let under = |p: &str, d: &str| {
        let d = d.trim_end_matches('/');
        p == d || p.starts_with(&format!("{d}/"))
    };
    o.own_tree()
        || GUEST_BINDS.iter().any(|d| under(path, d))
        || o.mounts.iter().any(|m| under(path, &m.dst))
}

/// Milestone 523 (tentative number): a folder that the build makes writable for every user so
/// that the program's data folder can be made below it, where the service mounts its data:
/// PostgreSQL's images make `/var/lib/postgresql` writable and keep their data in `$PGDATA`,
/// `/var/lib/postgresql/data`, which the import mounts from the data disk. The program writes
/// into the mount, so the read-only folder around it is no failure (four sessions of Milestone
/// 509 read the warning, and every run passed). A variable of the environment that names
/// another path below the folder, outside the mounts, keeps the warning: PostgreSQL 18's
/// `PGDATA=/var/lib/postgresql/18/docker` beside a mount on `/var/lib/postgresql/data`.
fn holds_the_mounted_data(o: &OciService, p: &str, image_env: &[(String, String)]) -> bool {
    let p = p.trim_end_matches('/');
    let below = |d: &str| d.trim_end_matches('/').starts_with(&format!("{p}/"));
    if !o.mounts.iter().any(|m| !m.tmpfs && below(&m.dst)) {
        return false;
    }
    !image_env.iter().chain(o.env.iter()).any(|(_, v)| {
        let v = canonical(v.trim_end_matches('/'));
        v.starts_with('/') && below(&v) && !covered(o, &v)
    })
}

/// The usual symbolic links of a Debian or Alpine root, so that a path names the folder that a
/// mount covers (`/var/run/postgresql` is under a mount on `/run`).
fn canonical(p: &str) -> String {
    for (from, to) in [("/var/run", "/run"), ("/var/lock", "/run/lock")] {
        if p == from || p.starts_with(&format!("{from}/")) {
            return format!("{to}{}", &p[from.len()..]);
        }
    }
    p.to_string()
}

/// `$NAME` and `${NAME}` in `w` from the image's `Env`; None when a name is not there.
fn expand(w: &str, env: &[(String, String)]) -> Option<String> {
    let mut out = String::new();
    let mut rest = w;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        let r = &rest[i + 1..];
        let (name, after) = if let Some(b) = r.strip_prefix('{') {
            let e = b.find('}')?;
            (&b[..e], &b[e + 1..])
        } else {
            let e = r
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(r.len());
            (&r[..e], &r[e..])
        };
        let v = env.iter().find(|(k, _)| k == name)?;
        out.push_str(&v.1);
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

/// Whether a `chmod` or `install -m` mode lets every user write: an octal mode whose last digit
/// has the write bit, or a symbolic mode that adds `w` for `o` or `a`.
fn world_writable(mode: &str) -> bool {
    if !mode.is_empty() && mode.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return mode.bytes().last().is_some_and(|d| (d - b'0') & 2 != 0);
    }
    mode.split(',').any(|c| {
        c.split_once(['+', '=']).is_some_and(|(who, what)| {
            (who.contains('o') || who.contains('a')) && what.contains('w')
        })
    })
}

/// The absolute paths that a build step's shell text makes writable for every user: `chmod MODE
/// PATH...` and `install ... -m MODE ... PATH...` (`--mode MODE`, `--mode=MODE`).
fn world_writable_paths(step: &str, env: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for cmd in step.split(['&', ';', '|', '\n']) {
        let w: Vec<String> = cmd
            .split_whitespace()
            .map(|x| x.trim_matches(['"', '\'']).to_string())
            .collect();
        let Some(at) = w.iter().position(|x| x == "chmod" || x == "install") else {
            continue;
        };
        let args = &w[at + 1..];
        let (mode, paths): (Option<String>, Vec<&String>) = if w[at] == "chmod" {
            let mut it = args.iter().filter(|a| !a.starts_with('-'));
            (it.next().cloned(), it.collect())
        } else {
            let mut mode = None;
            let mut paths = Vec::new();
            let mut i = 0;
            while i < args.len() {
                let a = &args[i];
                if a == "-m" || a == "--mode" {
                    mode = args.get(i + 1).cloned();
                    i += 2;
                    continue;
                }
                if let Some(v) = a.strip_prefix("--mode=") {
                    mode = Some(v.to_string());
                } else if !a.starts_with('-') {
                    paths.push(a);
                } else if a.starts_with("-o") || a.starts_with("-g") {
                    // -o USER, -g GROUP take the next word
                    if a.len() == 2 {
                        i += 1;
                    }
                }
                i += 1;
            }
            (mode, paths)
        };
        if !mode.as_deref().is_some_and(world_writable) {
            continue;
        }
        for p in paths {
            let Some(p) = expand(p, env) else { continue };
            let p = p.trim_end_matches('/');
            if p.starts_with('/') && p.len() > 1 && !p.contains(['*', '?', '$']) {
                out.push(canonical(p));
            }
        }
    }
    out
}

/// The absolute paths that a build step's shell text gives to one of `users` (the user that the
/// service runs as): `chown [-R] OWNER[:GROUP] PATH...` (Milestone 432, tentative number: the
/// Mastodon image's `chown -R mastodon:mastodon /opt/mastodon/tmp`, where Sidekiq writes at its
/// start). A folder that a build gives to the service's own user is a folder that it writes.
fn owned_paths(step: &str, users: &[String], env: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for cmd in step.split(['&', ';', '|', '\n']) {
        let w: Vec<String> = cmd
            .split_whitespace()
            .map(|x| x.trim_matches(['"', '\'']).to_string())
            .collect();
        let Some(at) = w.iter().position(|x| x == "chown") else {
            continue;
        };
        let mut args = w[at + 1..].iter().filter(|a| !a.starts_with('-'));
        let Some(owner) = args.next().and_then(|o| expand(o, env)) else {
            continue;
        };
        let owner = owner.split([':', '.']).next().unwrap_or("");
        if owner.is_empty() || owner == "root" || owner == "0" || !users.iter().any(|u| u == owner)
        {
            continue;
        }
        for p in args {
            let Some(p) = expand(p, env) else { continue };
            let p = p.trim_end_matches('/');
            if p.starts_with('/') && p.len() > 1 && !p.contains(['*', '?', '$']) {
                out.push(canonical(p));
            }
        }
    }
    out
}

/// The words of the reason that a service's command starts the Rails server, before and after
/// the folder (Milestone 463, tentative number); `hydo onboard --auto` reads them.
pub const RAILS_SERVER: &str = "its command starts the Rails server, which makes ";
pub const RAILS_SERVER_END: &str = " at its start (tmp/cache, tmp/pids and tmp/sockets)";

/// `<workdir>/tmp` when the command line `cmd` starts the Rails server (`rails s`, `rails
/// server`, `bin/rails server`, `bundle exec rails s`, also inside `sh -c`), whose folder is the
/// working directory: Rails::Server makes `tmp/cache`, `tmp/pids` and `tmp/sockets` there at its
/// start and writes `tmp/pids/server.pid`. None for another command or the root folder.
fn rails_server_tmp(cmd: &str, workdir: &str) -> Option<String> {
    let words: Vec<&str> = cmd
        .split_whitespace()
        .map(|w| w.trim_matches(['\'', '"']))
        .collect();
    let starts = words
        .windows(2)
        .any(|w| (w[0] == "rails" || w[0].ends_with("/rails")) && matches!(w[1], "s" | "server"));
    let wd = workdir.trim_end_matches('/');
    (starts && wd.starts_with('/') && wd.len() > 1).then(|| canonical(&format!("{wd}/tmp")))
}

/// An image whose programs will write to the service's read-only root: a volume that the image
/// declares (`VOLUME`, which Docker makes writable) and a folder that its build made writable
/// for every user (`chmod 1777 /etc/postgresql` in Immich's database image), each outside the
/// service's mounts. One warning per service.
pub fn read_only_root_warnings(oci: &[OciService]) -> Vec<String> {
    let mut out = Vec::new();
    for o in oci.iter().filter(|o| !o.own_tree()) {
        let cfg = o.img.config.get("config");
        let mut env: Vec<(String, String)> = Vec::new();
        for e in cfg
            .and_then(|c| c.get("Env"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if let Some((k, v)) = e.split_once('=') {
                env.push((k.to_string(), v.to_string()));
            }
        }
        let mut found: Vec<(String, String)> = Vec::new();
        let mut add = |p: String, why: String| {
            if !covered(o, &p) && !found.iter().any(|(x, _)| *x == p) {
                found.push((p, why));
            }
        };
        if let Some(v) = cfg
            .and_then(|c| c.get("Volumes"))
            .and_then(Value::as_object)
        {
            for p in v.keys() {
                let p = canonical(p.trim_end_matches('/'));
                add(p.clone(), format!("its image declares the volume {p}"));
            }
        }
        // the user that the service runs as: its `user:`, else the image's `User`, by name or
        // number (the part before a `:`)
        let users: Vec<String> = [
            o.user.as_str(),
            cfg.and_then(|c| c.get("User"))
                .and_then(Value::as_str)
                .unwrap_or(""),
        ]
        .iter()
        .map(|u| u.split(':').next().unwrap_or("").to_string())
        .filter(|u| !u.is_empty() && u != "root" && u != "0")
        .collect();
        for h in o
            .img
            .config
            .get("history")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let step = h.get("created_by").and_then(Value::as_str).unwrap_or("");
            for p in world_writable_paths(step, &env) {
                if holds_the_mounted_data(o, &p, &env) {
                    continue;
                }
                add(
                    p.clone(),
                    format!("its image's build makes {p} writable for every user"),
                );
            }
            if !step.contains("COPY ") {
                for p in owned_paths(step, &users, &env) {
                    add(
                        p.clone(),
                        format!(
                            "its image's build gives {p} to the user {} that it runs as",
                            users[0]
                        ),
                    );
                }
            }
        }
        // Milestone 463 (tentative number): Rails's server makes tmp/cache, tmp/pids and
        // tmp/sockets in the application's folder at its start, as any user (Chatwoot's image runs
        // as root, has no /app/tmp, and its build gives no folder to anyone)
        if let Some(t) = rails_server_tmp(&o.final_cmd, &o.workdir) {
            add(t.clone(), format!("{RAILS_SERVER}{t}{RAILS_SERVER_END}"));
        }
        if found.is_empty() {
            continue;
        }
        let whys: Vec<String> = found.iter().map(|(_, w)| w.clone()).collect();
        // Milestone 432 (tentative number): a line for each folder, which `hydo onboard --auto`
        // adds for a folder that the build gives to the service's user
        let ex: Vec<String> = found
            .iter()
            .map(|(p, _)| format!("`- {{tmpfs: true, dst: {p}, copy_up: true}}`"))
            .collect();
        // Milestone 445 (tentative number): a folder that holds the image's working directory
        // holds the program itself (Firefly III's /var/www, given to www-data, holds
        // /var/www/html): a tmpfs there copies the whole program into RAM, and a power cut
        // empties what it wrote there (Laravel's storage/), where Docker's container layer keeps it
        let wd = cfg
            .and_then(|c| c.get("WorkingDir"))
            .and_then(Value::as_str)
            .map(|w| canonical(w.trim_end_matches('/')))
            .unwrap_or_default();
        let holds: Vec<&String> = found
            .iter()
            .map(|(p, _)| p)
            .filter(|p| !wd.is_empty() && (wd == **p || wd.starts_with(&format!("{p}/"))))
            .collect();
        let tree = match holds.first() {
            Some(p) => format!(
                ". {p} holds the image's working directory {wd}, the program's own tree: a tmpfs \
                 there would copy it into RAM, and a power cut would empty what the program \
                 writes there; `writable: overlay` keeps the image's tree and the program's \
                 changes on the data disk, as Docker's container layer does"
            ),
            None => String::new(),
        };
        out.push(format!(
            "services: {}: {}, so its programs likely write there, but an image service's root \
             is read-only and no mount of the service covers {}: the service would fail at its \
             first write. Give it a mount there, for example {} (or a storage directory for \
             data that must last), or `writable: true`{tree}",
            o.svc,
            whys.join("; "),
            if found.len() == 1 { "it" } else { "them" },
            ex.join(" and "),
        ));
    }
    out
}

/// The default `max_wal_size` of PostgreSQL, in MiB.
const PG_MAX_WAL_MIB: u64 = 1024;

/// `max_wal_size=<value>` in a command line, in MiB (PostgreSQL's units; a bare number is MB).
fn max_wal_mib(cmd: &str) -> Option<u64> {
    let i = cmd
        .find("max_wal_size=")
        .or_else(|| cmd.find("max-wal-size="))?;
    let v: String = cmd[i + "max_wal_size=".len()..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
    let n: u64 = digits.parse().ok()?;
    let unit = v[digits.len()..].to_ascii_lowercase();
    Some(match unit.as_str() {
        "kb" => n.div_ceil(1024),
        "" | "mb" => n,
        "gb" => n * 1024,
        "tb" => n * 1024 * 1024,
        _ => return None,
    })
}

/// A PostgreSQL service whose own file system (`storage: {size_mib:}`) is smaller than the
/// write-ahead log that PostgreSQL keeps before a checkpoint (`max_wal_size`, 1 GiB by default):
/// Immich's database filled a storage of 384 MiB in a run of a few minutes (`PANIC: could not
/// write to file "pg_wal/xlogtemp..."`).
pub fn wal_warnings(oci: &[OciService], m: &Value) -> Vec<String> {
    let st = hydo_manifest::storage::of_manifest(m);
    let mut out = Vec::new();
    for o in oci.iter().filter(|o| o.version.is_none()) {
        let cfg = o.img.config.get("config");
        let pg_env = cfg
            .and_then(|c| c.get("Env"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|e| e.starts_with("PG_MAJOR=") || e.starts_with("PG_VERSION="));
        let pg_cmd = o
            .final_cmd
            .split(|c: char| c.is_whitespace() || c == '\'' || c == '"')
            .any(|w| w.rsplit('/').next() == Some("postgres"));
        if !pg_env && !pg_cmd {
            continue;
        }
        let Some(size) = st
            .iter()
            .find(|(n, _)| *n == o.service)
            .and_then(|(_, s)| s.size_mib)
        else {
            continue;
        };
        let (wal, from) = match max_wal_mib(&o.final_cmd) {
            Some(w) => (w, "its command's max_wal_size"),
            None => (
                PG_MAX_WAL_MIB,
                "PostgreSQL's default max_wal_size; the image's configuration file may set more",
            ),
        };
        if size > wal {
            continue;
        }
        out.push(format!(
            "services: {}: PostgreSQL keeps up to {wal} MiB of write-ahead log in pg_wal before a \
             checkpoint ({from}), and its storage has {size} MiB: a run that writes much fills \
             it, and PostgreSQL stops with `PANIC: could not write to file \"pg_wal/...\"`. Make \
             storage.size_mib larger, or pass a smaller limit in cmd: (`-c \
             max_wal_size={}MB`)",
            o.svc,
            (size / 2).max(32)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 482 (tentative number): a manifest's own /etc/hosts without the guest's host
    /// name warns on the architecture whose name it lacks; hydo's own /etc/hosts never does.
    /// Milestone 488 (tentative number): a manifest's own /etc/hosts must name each service's
    /// host name at its address once the services have their own host names.
    #[test]
    fn own_hosts_without_a_services_host_name_warns() {
        let m = |hosts: &str, on: bool| {
            json!({"network": "bridge", "guest": {"service_hostnames": on},
                   "root": {"text": {"/etc/hosts": hosts}},
                   "services": [{"name": "kafka_1", "addr": "10.89.0.11", "hostname": "kafka-1"},
                                {"name": "zk", "addr": "10.89.0.12"}]})
        };
        let good = "127.0.0.1 localhost\n10.89.0.11 kafka_1 kafka-1\n10.89.0.12 zk\n";
        assert!(service_hostname_warnings(&m(good, true)).is_empty());
        let bad = "127.0.0.1 localhost\n10.89.0.11 kafka_1\n10.89.0.13 zk\n";
        let w = service_hostname_warnings(&m(bad, true));
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("service kafka_1: its host name kafka-1"));
        assert!(w[1].contains("service zk: its host name zk"));
        assert!(service_hostname_warnings(&m(bad, false)).is_empty());
    }

    #[test]
    fn own_hosts_without_the_guests_host_name_warns() {
        use serde_json::json;
        let with = |hosts: &str| json!({"root": {"text": {"/etc/hosts": hosts}}});
        assert!(hosts_own_name_warnings(&json!({"name": "x"}), "arm64").is_empty());
        let old = with("127.0.0.1 localhost\n10.89.0.11 kafka\n");
        let w = hosts_own_name_warnings(&old, "arm64");
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("host name hvm (arm64") && w[0].contains("127.0.1.1 hvm (none)"));
        assert!(w[0].contains("UnknownHostException: hvm"), "{}", w[0]);
        assert!(hosts_own_name_warnings(&old, "x86_64")[0].contains("host name (none)"));
        let mac_only = with("127.0.0.1 localhost\n127.0.1.1 hvm\n");
        assert!(hosts_own_name_warnings(&mac_only, "arm64").is_empty());
        assert_eq!(hosts_own_name_warnings(&mac_only, "x86_64").len(), 1);
        let both = with("127.0.0.1 localhost\n127.0.1.1 hvm (none)\n");
        assert!(hosts_own_name_warnings(&both, "arm64").is_empty());
        assert!(hosts_own_name_warnings(&both, "x86_64").is_empty());
    }

    /// Milestone 443 (tentative number): an image service that starts s6-overlay's /init
    /// without pid_namespace: true gets a warning that names the key.
    /// Milestone 512 (tentative number): a service of a user that is not root on a port below
    /// 1024 warns until `guest.container_sysctls` or the epoch 10 sets Docker's value.
    #[test]
    fn a_low_port_of_a_user_that_is_not_root_warns() {
        use serde_json::json;
        let mut o = crate::oci::test_service("app", Value::Null, Value::Null, false);
        o.user = "www-data".into();
        let m = |port: u64, guest: Value, own: Value| json!({"guest": guest, "services": [{"name": "app", "port": port, "sysctls": own}]});
        let none = Value::Null;
        let w = low_port_warnings(std::slice::from_ref(&o), &m(80, json!({}), none.clone()), 9);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].contains("runs as the user www-data and listens on port 80"),
            "{w:?}"
        );
        assert!(w[0].contains("guest: {container_sysctls: true}"), "{w:?}");
        for (port, guest, own, epoch) in [
            (8080, json!({}), none.clone(), 9),
            (80, json!({"container_sysctls": true}), none.clone(), 9),
            (80, json!({}), none.clone(), 10),
            (
                80,
                json!({}),
                json!({"net.ipv4.ip_unprivileged_port_start": 0}),
                9,
            ),
        ] {
            let w = low_port_warnings(std::slice::from_ref(&o), &m(port, guest, own), epoch);
            assert!(w.is_empty(), "{port} {epoch}: {w:?}");
        }
        let off = m(80, json!({"container_sysctls": false}), none.clone());
        assert_eq!(
            low_port_warnings(std::slice::from_ref(&o), &off, 10).len(),
            1
        );
        o.user = "0:0".into();
        assert!(low_port_warnings(&[o], &m(80, json!({}), none), 9).is_empty());
    }

    #[test]
    fn s6_overlay_without_a_pid_namespace_warns() {
        use serde_json::json;
        let svc = |cmd: &str, ent: &str, env: &[&str], pidns: bool| {
            let mut o = crate::oci::test_service(
                "web",
                json!({"config": {"Entrypoint": [ent], "Env": env}}),
                Value::Null,
                false,
            );
            o.final_cmd = cmd.into();
            o.pid_namespace = pidns;
            o
        };
        let w = pid1_warnings(&[svc("'/init'", "/init", &["PORT=3000"], false)]);
        assert_eq!(w.len(), 1);
        assert!(
            w[0].starts_with("services: web: its image starts s6-overlay's /init"),
            "{w:?}"
        );
        assert!(w[0].contains("`pid_namespace: true`"), "{w:?}");
        assert!(pid1_warnings(&[svc("'/init'", "/init", &[], true)]).is_empty());
        // linuxserver.io: the image's own entrypoint and S6_ variables
        assert_eq!(
            pid1_warnings(&[svc("'/entry'", "/entry", &["S6_VERBOSITY=1"], false)]).len(),
            1
        );
        // the manifest's entrypoint starts another program
        assert!(pid1_warnings(&[svc(
            "'/bin/sh' '-c' 'x'",
            "/init",
            &["S6_VERBOSITY=1"],
            false
        )])
        .is_empty());
    }
    use crate::oci::test_service;
    use serde_json::json;

    #[test]
    fn modes_that_let_everyone_write() {
        for m in [
            "777", "1777", "0777", "3777", "2777", "666", "o+w", "a+rwx", "ugo+w", "go+w",
        ] {
            assert!(world_writable(m), "{m}");
        }
        for m in ["755", "0755", "1755", "u+w", "g+w", "+x", "644", ""] {
            assert!(!world_writable(m), "{m}");
        }
    }

    #[test]
    fn paths_of_build_steps() {
        let env = vec![("PGDATA".to_string(), "/var/lib/postgresql/data".to_string())];
        // Immich's database image
        assert_eq!(
            world_writable_paths(
                "RUN |4 PG_MAJOR=14 /bin/sh -c chmod 1777 /etc/postgresql # buildkit",
                &env
            ),
            ["/etc/postgresql"]
        );
        // the official PostgreSQL image
        assert_eq!(
            world_writable_paths(
                "/bin/sh -c mkdir -p \"$PGDATA\" && chown -R postgres:postgres \"$PGDATA\" && chmod 1777 \"$PGDATA\"",
                &env
            ),
            ["/var/lib/postgresql/data"]
        );
        assert_eq!(
            world_writable_paths(
                "RUN install --verbose --directory --owner postgres --group postgres --mode 3777 /var/run/postgresql",
                &env
            ),
            ["/run/postgresql"]
        );
        assert!(
            world_writable_paths("chmod 755 /usr/local/bin/x && chmod -R 777 /tmp/x", &env)
                .iter()
                .all(|p| p == "/tmp/x")
        );
        // a variable the image does not set is left out
        assert!(world_writable_paths("chmod 777 $HOME", &env).is_empty());
    }

    /// Milestone 432 (tentative number): the Mastodon image gives /opt/mastodon/tmp to its user,
    /// where Sidekiq writes a marker at its start (`Errno::EROFS` in the `--auto` folder of
    /// Milestone 430). The folder given to root, or copied with an owner, does not count.
    #[test]
    fn a_folder_given_to_the_services_user_warns() {
        let cfg = json!({
            "config": {"User": "mastodon", "Env": ["RAILS_ENV=production"]},
            "history": [
                {"created_by": "COPY --chown=mastodon:mastodon . /opt/mastodon/ # buildkit"},
                {"created_by": "RUN |9 UID=991 GID=991 /bin/bash -o pipefail -o errexit -c mkdir -p /opt/mastodon/public/system;   chown mastodon:mastodon /opt/mastodon/public/system;   chown -R mastodon:mastodon /opt/mastodon/tmp; # buildkit"},
                {"created_by": "RUN /bin/sh -c chown -R root:root /usr/local/bundle"}
            ]
        });
        let web = test_service(
            "web",
            cfg.clone(),
            json!([{"src": "/data/vol/system", "dst": "/opt/mastodon/public/system"}]),
            false,
        );
        let w = read_only_root_warnings(&[web]);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].starts_with("services: web: its image's build gives /opt/mastodon/tmp to the user mastodon that it runs as, so its programs likely write there"),
            "{}",
            w[0]
        );
        assert!(
            w[0].contains("for example `- {tmpfs: true, dst: /opt/mastodon/tmp, copy_up: true}` (or a storage"),
            "{}",
            w[0]
        );
        assert!(
            !w[0].contains("/usr/local/bundle") && !w[0].contains("dst: /opt/mastodon,"),
            "{}",
            w[0]
        );
        // the folder under a mount, and an image that runs as root
        let fixed = test_service(
            "web",
            cfg,
            json!([
                {"src": "/data/vol/system", "dst": "/opt/mastodon/public/system"},
                {"tmpfs": true, "dst": "/opt/mastodon/tmp", "copy_up": true}
            ]),
            false,
        );
        assert!(read_only_root_warnings(&[fixed]).is_empty());
        let root = test_service(
            "web",
            json!({"config": {}, "history": [{"created_by": "RUN chown -R 0:0 /srv && chown app /opt/x"}]}),
            json!([]),
            false,
        );
        assert!(read_only_root_warnings(&[root]).is_empty());
    }

    /// Milestone 463 (tentative number): an image service whose command starts the Rails server
    /// (Chatwoot's `rails`, which runs as root in `/app`) warns about `<workdir>/tmp`, which the
    /// server makes at its start; another command, a mount there, or the root folder does not.
    #[test]
    fn the_rails_server_warns_about_its_tmp_folder() {
        let svc = |cmd: &str, wd: &str, mounts: Value| {
            let mut o = test_service(
                "rails",
                json!({"config": {"WorkingDir": "/app", "Env": []}, "history": [{"created_by": "COPY /app /app # buildkit"}]}),
                mounts,
                false,
            );
            o.final_cmd = cmd.into();
            o.workdir = wd.into();
            o
        };
        let chatwoot =
            "'docker/entrypoints/rails.sh' 'bundle' 'exec' 'rails' 's' '-p' '3000' '-b' '0.0.0.0'";
        let w = read_only_root_warnings(&[svc(chatwoot, "/app", json!([]))]);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].starts_with("services: rails: its command starts the Rails server, which makes /app/tmp at its start (tmp/cache, tmp/pids and tmp/sockets), so its programs likely write there"),
            "{}",
            w[0]
        );
        assert!(
            w[0].contains("`- {tmpfs: true, dst: /app/tmp, copy_up: true}`"),
            "{}",
            w[0]
        );
        for cmd in [
            "'bin/rails' 'server'",
            "'/bin/sh' '-c' 'bundle exec rails server -b 0.0.0.0'",
            "'./bin/rails' 's'",
        ] {
            assert_eq!(
                rails_server_tmp(cmd, "/srv/app/").as_deref(),
                Some("/srv/app/tmp"),
                "{cmd}"
            );
        }
        for (cmd, wd) in [
            (
                "'bundle' 'exec' 'sidekiq' '-C' 'config/sidekiq.yml'",
                "/app",
            ),
            ("'bundle' 'exec' 'rails' 'db:migrate'", "/app"),
            ("'rails.sh' 's'", "/app"),
            ("'rails' 's'", "/"),
        ] {
            assert_eq!(rails_server_tmp(cmd, wd), None, "{cmd} in {wd}");
        }
        let mounted = svc(
            chatwoot,
            "/app",
            json!([{"tmpfs": true, "dst": "/app/tmp", "copy_up": true}]),
        );
        assert!(read_only_root_warnings(&[mounted]).is_empty());
    }

    /// Milestone 445 (tentative number): a folder given to the service's user that holds the
    /// image's working directory (Firefly III's /var/www and /var/www/html) says so, with
    /// `writable: overlay`; a folder beside the working directory does not.
    #[test]
    fn a_folder_that_holds_the_working_directory_names_the_overlay() {
        let cfg = json!({
            "config": {"User": "www-data", "WorkingDir": "/var/www/html", "Env": []},
            "history": [
                {"created_by": "RUN /bin/sh -c chown -R www-data:www-data /var/www /composer"}
            ]
        });
        let app = test_service("app", cfg, json!([]), false);
        let w = read_only_root_warnings(&[app]);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].ends_with(". /var/www holds the image's working directory /var/www/html, the program's own tree: a tmpfs there would copy it into RAM, and a power cut would empty what the program writes there; `writable: overlay` keeps the image's tree and the program's changes on the data disk, as Docker's container layer does"),
            "{}",
            w[0]
        );
        let cfg = json!({
            "config": {"User": "www-data", "WorkingDir": "/app", "Env": []},
            "history": [{"created_by": "RUN chown -R www-data /var/www"}]
        });
        let w = read_only_root_warnings(&[test_service("app", cfg, json!([]), false)]);
        assert!(!w[0].contains("working directory"), "{}", w[0]);
    }

    /// Milestone 523 (tentative number): PostgreSQL's images make `/var/lib/postgresql`
    /// writable for every user and keep their data in `$PGDATA` below it, which the service
    /// mounts: no warning. PostgreSQL 18's `PGDATA` elsewhere below it, outside the mount, and a
    /// folder without a mount below it, still warn.
    #[test]
    fn a_writable_folder_around_the_mounted_data_does_not_warn() {
        let pg = |pgdata: &str| {
            json!({
                "config": {"Env": [format!("PGDATA={pgdata}")], "Volumes": {pgdata: {}}},
                "history": [
                    {"created_by": "RUN /bin/sh -c set -eux; install --verbose --directory --owner postgres --group postgres --mode 1777 /var/lib/postgresql # buildkit"}
                ]
            })
        };
        let data = json!([{"src": "/data/vol/db", "dst": "/var/lib/postgresql/data"}]);
        let w = read_only_root_warnings(&[test_service(
            "db",
            pg("/var/lib/postgresql/data"),
            data.clone(),
            false,
        )]);
        assert!(w.is_empty(), "{w:?}");
        let w = read_only_root_warnings(&[test_service(
            "db",
            pg("/var/lib/postgresql/18/docker"),
            data,
            false,
        )]);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].contains("its image's build makes /var/lib/postgresql writable for every user"),
            "{}",
            w[0]
        );
        let w = read_only_root_warnings(&[test_service(
            "db",
            pg("/var/lib/postgresql/data"),
            json!([]),
            false,
        )]);
        assert!(w[0].contains("/var/lib/postgresql writable"), "{}", w[0]);
    }

    #[test]
    fn a_folder_the_image_writes_outside_the_mounts_warns() {
        let cfg = json!({
            "config": {"Env": ["PGDATA=/var/lib/postgresql/data"], "Volumes": {"/var/lib/postgresql/data": {}}},
            "history": [
                {"created_by": "RUN /bin/sh -c chmod 1777 /etc/postgresql # buildkit"},
                {"created_by": "RUN /bin/sh -c mkdir -p /var/run/postgresql && chmod 3777 /var/run/postgresql"}
            ]
        });
        let bare = test_service("database", cfg.clone(), json!([]), false);
        let w = read_only_root_warnings(&[bare]);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("services: database: its image declares the volume /var/lib/postgresql/data; its image's build makes /etc/postgresql writable"), "{}", w[0]);
        assert!(w[0].contains("/run/postgresql"), "{}", w[0]);
        // Immich's example after its fix: each place under a mount
        let fixed = test_service(
            "database",
            cfg.clone(),
            json!([
                {"tmpfs": true, "dst": "/run", "copy_up": true},
                {"src": "/data/vol/database", "dst": "/var/lib/postgresql", "copy_up": true},
                {"tmpfs": true, "dst": "/etc/postgresql", "copy_up": true}
            ]),
            false,
        );
        assert!(read_only_root_warnings(&[fixed]).is_empty());
        let writable = test_service("database", cfg, json!([]), true);
        assert!(read_only_root_warnings(&[writable]).is_empty());
    }

    #[test]
    fn top_level_env_that_image_services_lack_warns() {
        let mut a = test_service("web", json!({}), json!([]), false);
        a.env.push(("PAPERLESS_SECRET_KEY".into(), "x".into()));
        let b = test_service("worker", json!({}), json!([]), false);
        let m = json!({"env": {"PAPERLESS_SECRET_KEY": "x", "HYDO_X": "1"}});
        let w = env_warnings(&[a, b], &m);
        assert_eq!(w.len(), 1);
        assert!(
            w[0].starts_with("env: PAPERLESS_SECRET_KEY reaches the workload, the checks and the services of the guest's own root, but not the image service worker:"),
            "{}",
            w[0]
        );
        assert!(env_warnings(&[], &m).is_empty());
        assert!(env_warnings(
            &[test_service("w", json!({}), json!([]), false)],
            &json!({})
        )
        .is_empty());
    }

    #[test]
    fn image_services_without_dev_shm_warn_until_the_launcher_gives_one() {
        let with = test_service(
            "db",
            json!({}),
            json!([{"tmpfs": true, "dst": "/dev/shm", "size": "128m"}]),
            false,
        );
        let without = test_service("worker", json!({}), json!([]), false);
        let w = dev_shm_warnings(&[with, without], 7);
        assert_eq!(w.len(), 1);
        assert!(
            w[0].starts_with("services: worker has no /dev/shm of its own"),
            "{}",
            w[0]
        );
        let without = test_service("worker", json!({}), json!([]), false);
        assert!(dev_shm_warnings(&[without], 8).is_empty());
    }

    /// hydo 0.13.1: a readiness check that an import of hydo 0.13.0 wrote with `chpst -u`
    /// warns when the check runs as the service's user, and names the words to remove.
    #[test]
    fn a_readiness_check_with_chpst_warns_from_the_epoch_8() {
        let m = |ready: &str, guest: Value| json!({"guest": guest, "services": [{"name": "server", "ready": ready}]});
        let old = "timeout 30 hydo-oci server /.hydo/busybox chpst -u 1000 curl -f http://127.0.0.1:3000/healthz";
        let w = ready_chpst_warnings(&m(old, json!({})), 8);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].starts_with("services: server: ready: runs `/.hydo/busybox chpst -u 1000`"),
            "{}",
            w[0]
        );
        assert!(
            w[0].contains("Remove `/.hydo/busybox chpst -u 1000` from ready:"),
            "{}",
            w[0]
        );
        // `chpst -u` without busybox, and shell quotes around the words
        let q = "timeout 5 hydo-oci server 'chpst' '-u' '1001:1001' /bin/sh /scripts/ready.sh";
        let w = ready_chpst_warnings(&m(q, json!({})), 8);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("`chpst -u 1001:1001`"), "{}", w[0]);
        // before the epoch 8, or with guest.ready_as_user: false, the check runs as root
        assert!(ready_chpst_warnings(&m(old, json!({})), 7).is_empty());
        assert!(ready_chpst_warnings(&m(old, json!({"ready_as_user": false})), 8).is_empty());
        assert_eq!(
            ready_chpst_warnings(&m(old, json!({"ready_as_user": true})), 7).len(),
            1
        );
        // the import of 0.13.1, root, and hydo-oci of another service
        let new = "timeout 30 hydo-oci server curl -f http://127.0.0.1:3000/healthz";
        assert!(ready_chpst_warnings(&m(new, json!({})), 8).is_empty());
        let root = "timeout 30 hydo-oci server /.hydo/busybox chpst -u root curl -f x";
        assert!(ready_chpst_warnings(&m(root, json!({})), 8).is_empty());
        let other = "timeout 30 hydo-oci db /.hydo/busybox chpst -u 1000 pg_isready";
        assert!(ready_chpst_warnings(&m(other, json!({})), 8).is_empty());
        // every warning of the module has it
        assert_eq!(warnings(&[], &m(old, json!({})), 8).len(), 1);
    }

    #[test]
    fn a_postgres_storage_smaller_than_its_wal_warns() {
        let pg = json!({"config": {"Env": ["PG_MAJOR=14"]}});
        let m = |size: u64| json!({"services": [{"name": "database", "storage": {"dir": "vol/database", "size_mib": size}}]});
        let s = test_service("database", pg.clone(), json!([]), false);
        let w = wal_warnings(&[s], &m(384));
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("1024 MiB of write-ahead log"), "{}", w[0]);
        assert!(w[0].contains("its storage has 384 MiB"), "{}", w[0]);
        assert!(w[0].contains("max_wal_size=192MB"), "{}", w[0]);
        let s = test_service("database", pg.clone(), json!([]), false);
        assert!(wal_warnings(&[s], &m(2048)).is_empty());
        let mut s = test_service("database", pg, json!([]), false);
        s.final_cmd = "postgres -c max_wal_size=128MB".into();
        assert!(wal_warnings(&[s], &m(384)).is_empty());
        // not PostgreSQL
        let s = test_service("database", json!({}), json!([]), false);
        assert!(wal_warnings(&[s], &m(64)).is_empty());
        assert_eq!(max_wal_mib("postgres -c max_wal_size=5GB"), Some(5120));
        assert_eq!(max_wal_mib("postgres -c max_wal_size=512"), Some(512));
        assert_eq!(max_wal_mib("postgres"), None);
    }
}
