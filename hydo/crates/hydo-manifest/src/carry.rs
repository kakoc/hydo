//! Milestone 528 (tentative number): the files of the run's folder that a power cut carries.
//!
//! The recovery boot after a power cut starts from the snapshot before provisioning, so `/tmp` is
//! empty there, as on a real machine. A test's client is not the system under test, though: a
//! sign-in, a token, or the last value a check saw belong to the client, which a real client keeps
//! across the server's power loss. A check that read such a file found nothing after every power
//! cut and reported a false loss (campaign T's Flagsmith folder kept its session in
//! `/tmp/hydo/api.session`).
//!
//! The rule: a power cut carries every file and folder of the run's folder [`RUN_DIR`] that the
//! test names, as the first boot left it at the cut. The test is the commands and checks of the
//! folder's `workload/` and `checks/` (with their helpers) and the manifest's own commands
//! (`workload:`, `provision:`, `invariants:`, `test:`). A name counts when it is written out: a
//! name built at run time (`/tmp/hydo/resp.$i`) is not found, and a folder whose name is written
//! out (`/tmp/hydo/state/$i`) is carried whole. hydo's own files there ([`own`]) keep their own
//! rules. [`names`] finds the names; `hydo build` writes them into the image, and `hydo build
//! --check` names them, and warns of a file elsewhere in `/tmp` that a command keeps for a check
//! ([`outside`]).

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The run's folder in the guest (`$H`, the host controller's layout).
pub const RUN_DIR: &str = "/tmp/hydo";

/// A test file read for names larger than this is skipped (a program, not a script).
const MAX_SCAN: u64 = 4 << 20;

/// A name of the run's folder and where the test names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The name in the run's folder (a file or a folder).
    pub name: String,
    /// The test files (`workload/first_init`) and manifest keys (`hydo.yaml workload`) that name
    /// it, in order.
    pub by: Vec<String>,
}

/// A path of `/tmp` outside the run's folder that a check and a command of the workload both
/// name: a power cut loses it ([`outside`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outside {
    pub path: String,
    /// The checks that name it.
    pub checks: Vec<String>,
    /// The commands of the workload (and provisioning) that name it.
    pub commands: Vec<String>,
}

/// Whether `name` is one of hydo's own files of the run's folder: the acknowledged, failed and
/// outcome files and the faults (each with its own rule after a cut), the logs, the jobs' marks,
/// and the folders of the composer, the walk, the fake world and the image services.
pub fn own(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "acked",
        "failed",
        "outcomes",
        "faults",
        "compose",
        "web",
        "grpc",
        "ns",
        "perf",
        "on",
        "uts",
        "xtables.lock",
        "storage.list",
        "show.out",
        "carry.list",
        "world.sock",
        "oci-tmpfs",
        "oci-img",
    ];
    const PREFIXES: &[&str] = &["log.", "cost.", "compare.", "clock."];
    NAMES.contains(&name)
        || PREFIXES.iter().any(|p| name.starts_with(p))
        || name.ends_with(".log")
        || name.ends_with(".log.old")
        || (name.starts_with("job.") && name.ends_with(".done"))
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// The paths under `prefix` (`/tmp/` or `/tmp/hydo/`) that `text` writes out, each as its first
/// name after the prefix and whether a `/` follows it (a folder). A name that a character of the
/// shell or of a format string continues (`$`, `{`, `*`, `%`, ...) is built at run time and left
/// out, and so is a name that ends in `.`, `-` or `_` (the start of a built name).
fn paths_under(text: &str, prefix: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(prefix) {
        let at = from + i;
        from = at + prefix.len();
        // `/var/tmp/hydo/x` or `/oci/db/tmp/hydo` is another folder
        if text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '/')
        {
            continue;
        }
        let rest = &text[from..];
        let end = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
        let name = &rest[..end];
        let next = rest[end..].chars().next();
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.ends_with(['.', '-', '_'])
            || next.is_some_and(|c| matches!(c, '$' | '{' | '*' | '?' | '[' | '`' | '%' | '('))
        {
            continue;
        }
        out.push((name.to_string(), next == Some('/')));
    }
    out
}

/// The names of the run's folder that `text` writes out, without hydo's own ([`own`]).
pub fn names_in(text: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for (n, _) in paths_under(text, &format!("{RUN_DIR}/")) {
        if !own(&n) && !v.contains(&n) {
            v.push(n);
        }
    }
    v
}

/// Every text of the test with where it comes from, and whether it is a check: the manifest's
/// own commands, then the files of `workload/` and `checks/` beside it (helpers too), in name
/// order.
fn texts(m: &Value, dir: &Path) -> Vec<(String, bool, String)> {
    let mut out = Vec::new();
    for (key, check) in [
        ("workload", false),
        ("provision", false),
        ("test", false),
        ("invariants", true),
    ] {
        if let Some(v) = m.get(key) {
            let mut t = String::new();
            strings(v, &mut t);
            if !t.is_empty() {
                out.push((format!("hydo.yaml {key}"), check, t));
            }
        }
    }
    for (sub, check) in [("workload", false), ("checks", true)] {
        let mut files = Vec::new();
        walk(&dir.join(sub), &mut files);
        files.sort();
        for f in files {
            let Ok(b) = std::fs::read(&f) else { continue };
            let rel = f
                .strip_prefix(dir)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| f.to_string_lossy().into_owned());
            out.push((rel, check, String::from_utf8_lossy(&b).into_owned()));
        }
    }
    out
}

fn strings(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => {
            out.push_str(s);
            out.push('\n');
        }
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

fn walk(d: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = std::fs::metadata(&p) else {
            continue;
        };
        if md.is_dir() {
            walk(&p, out);
        } else if md.is_file() && md.len() <= MAX_SCAN {
            out.push(p);
        }
    }
}

/// The names of the run's folder that the test of manifest `m` (its data after the composer's
/// expansion) and of the folder `dir` beside it writes out, in name order, each with where.
pub fn names(m: &Value, dir: &Path) -> Vec<Named> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (wh, _, t) in texts(m, dir) {
        for n in names_in(&t) {
            let e = by.entry(n).or_default();
            if !e.contains(&wh) {
                e.push(wh.clone());
            }
        }
    }
    by.into_iter()
        .map(|(name, by)| Named { name, by })
        .collect()
}

/// The paths of `/tmp` outside the run's folder that a check and a command of the workload both
/// write out: what the workload keeps there for a check, which a power cut loses.
pub fn outside(m: &Value, dir: &Path) -> Vec<Outside> {
    let mut seen: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for (wh, check, t) in texts(m, dir) {
        for (n, _) in paths_under(&t, "/tmp/") {
            // the run's folder, and hydo's own clients' folders (`/tmp/hydo-drive`)
            if n == "hydo" || n.starts_with("hydo-") || n.starts_with("hydo.") {
                continue;
            }
            let e = seen.entry(format!("/tmp/{n}")).or_default();
            let l = if check { &mut e.0 } else { &mut e.1 };
            if !l.contains(&wh) {
                l.push(wh.clone());
            }
        }
    }
    seen.into_iter()
        .filter(|(_, (c, w))| !c.is_empty() && !w.is_empty())
        .map(|(path, (checks, commands))| Outside {
            path,
            checks,
            commands,
        })
        .collect()
}

/// `guest.files_after_cut` of manifest `m`: its value, or None without the key (the image's
/// fingerprint epoch then decides).
pub fn key(m: &Value) -> Option<bool> {
    m.get("guest")
        .and_then(|g| g.get("files_after_cut"))
        .and_then(Value::as_bool)
}

/// The text of the image's carry file ([`names`], one per line; empty: no file).
pub fn file_text(names: &[Named]) -> String {
    names.iter().map(|n| format!("{}\n", n.name)).collect()
}

/// The names of an image's carry file.
pub fn parse_file(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.chars().all(name_char) && !own(l))
        .map(str::to_string)
        .collect()
}

/// The lines of `hydo build --check` for the files of the run's folder: what a power cut carries
/// (`on`), or a warning that it carries nothing that the test names (`!on`), and a warning for
/// each file elsewhere in `/tmp` that the workload keeps for a check.
pub fn check_lines(m: &Value, dir: &Path, on: bool, epoch: u64) -> (Vec<String>, Vec<String>) {
    let mut info = Vec::new();
    let mut warn = Vec::new();
    let named = names(m, dir);
    let list = |v: &[String]| v.join(", ");
    if !named.is_empty() {
        let what: Vec<String> = named
            .iter()
            .map(|n| format!("{RUN_DIR}/{} ({})", n.name, list(&n.by)))
            .collect();
        if on {
            info.push(format!(
                "hydo-build: a power cut carries the files of {RUN_DIR} that the test names into the recovery boot: {}",
                what.join("; ")
            ));
        } else {
            warn.push(format!(
                "a power cut carries no file of {RUN_DIR} into the recovery boot of an image of the fingerprint epoch {epoch}, and the test names {}: a check that reads one after a power cut finds nothing there and can report a false loss. Set guest.files_after_cut: true (MANIFEST.md, \"Files after a power cut\")",
                what.join("; ")
            ));
        }
    }
    for o in outside(m, dir) {
        warn.push(format!(
            "{} is kept by {} and read by {}: a power cut empties /tmp, so the recovery boot's check finds nothing there and can report a false loss. Keep it in {RUN_DIR}/ instead, whose files that the test names a power cut carries (MANIFEST.md, \"Files after a power cut\")",
            o.path,
            list(&o.commands),
            list(&o.checks)
        ));
    }
    (info, warn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_out_name_counts_and_a_built_one_does_not() {
        let t = "echo \"$out\" | tail -n 1 > /tmp/hydo/api.session\n\
                 read a b < /tmp/hydo/api.session\n\
                 curl -o /tmp/hydo/resp.$i x; cat /tmp/hydo/resp.1 /tmp/hydo/st/$i\n\
                 p = '/tmp/hydo/' + n; q = f'/tmp/hydo/{n}'; r = '/tmp/hydo/r-%d' % i\n\
                 grep x /tmp/hydo/kafka.log $HYDO_ACKED /tmp/hydo/acked /tmp/hydo/job.m.done\n\
                 ls /var/tmp/hydo/no /oci/db/tmp/hydo/no2 \"${D:-/tmp/hydo/last}\"";
        assert_eq!(
            names_in(t),
            ["api.session", "resp.1", "st", "last"].map(String::from)
        );
        assert!(paths_under(t, "/tmp/hydo/").contains(&("st".to_string(), true)));
    }

    #[test]
    fn hydo_s_own_files_are_not_carried() {
        for n in [
            "acked",
            "outcomes",
            "failed",
            "faults",
            "redis.log",
            "kafka.log.old",
            "job.migrate.done",
            "log.e1",
            "compose",
            "web",
        ] {
            assert!(own(n), "{n}");
        }
        for n in ["api.session", "last_version", "rules-db", "kv", "state"] {
            assert!(!own(n), "{n}");
        }
        assert_eq!(
            parse_file("api.session\n\nacked\nst\n../x\n"),
            ["api.session", "st"]
        );
    }

    /// A folder of its own for one test (removed at its end).
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(files: &[(&str, &str)]) -> Folder {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = Folder(std::env::temp_dir().join(format!(
            "hydo-carry-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        )));
        for (p, t) in files {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        d
    }

    #[test]
    fn the_folder_s_commands_checks_and_helpers_and_the_manifest_s_commands_are_read() {
        let d = folder(&[
            (
                "workload/first_api_init",
                "#!/bin/sh\nout=$(x) || exit 1\necho \"$out\" > /tmp/hydo/api.session\n",
            ),
            (
                "checks/eventually_api",
                "#!/bin/sh\nread t p e < /tmp/hydo/api.session\n",
            ),
            ("workload/helper_api.py", "open('/tmp/hydo/py.state')\n"),
            ("workload/helper_dir/x.sh", "cat /tmp/hydo/deep\n"),
        ]);
        let m = serde_json::json!({
            "services": [{"name": "db", "setup": "touch /tmp/hydo/svc.mark"}],
            "invariants": [{"id": "v", "cmd": "cat /tmp/hydo/last_version"}],
            "workload": {"run": "echo 1 > /tmp/hydo/last_version"}
        });
        let n = names(&m, d.path());
        let got: Vec<(&str, Vec<&str>)> = n
            .iter()
            .map(|x| (x.name.as_str(), x.by.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "api.session",
                    vec!["workload/first_api_init", "checks/eventually_api"]
                ),
                ("deep", vec!["workload/helper_dir/x.sh"]),
                (
                    "last_version",
                    vec!["hydo.yaml workload", "hydo.yaml invariants"]
                ),
                ("py.state", vec!["workload/helper_api.py"]),
            ]
        );
        assert_eq!(file_text(&n), "api.session\ndeep\nlast_version\npy.state\n");
        // a service's own setup is not the test: its marks keep their rule
        assert!(!n.iter().any(|x| x.name == "svc.mark"));
    }

    #[test]
    fn a_file_elsewhere_in_tmp_that_the_workload_keeps_for_a_check_is_named() {
        let d = folder(&[
            ("workload/first_login", "#!/bin/sh\nlogin > /tmp/token\n"),
            ("checks/eventually_read", "#!/bin/sh\nT=$(cat /tmp/token)\n"),
            (
                "checks/always_x",
                "#!/bin/sh\nls /tmp/only-check /tmp/hydo-drive/x\n",
            ),
            (
                "workload/parallel_driver_w",
                "#!/bin/sh\ncat /tmp/hydo-drive/x\n",
            ),
        ]);
        let o = outside(&serde_json::json!({}), d.path());
        assert_eq!(
            o,
            vec![Outside {
                path: "/tmp/token".into(),
                checks: vec!["checks/eventually_read".into()],
                commands: vec!["workload/first_login".into()],
            }]
        );
        let (info, warn) = check_lines(&serde_json::json!({}), d.path(), true, 10);
        assert!(info.is_empty());
        assert_eq!(warn.len(), 1);
        assert!(warn[0].starts_with("/tmp/token is kept by workload/first_login and read by checks/eventually_read: a power cut empties /tmp"));
    }

    #[test]
    fn check_says_what_a_cut_carries_or_warns_when_it_carries_nothing() {
        let d = folder(&[
            (
                "workload/first_a",
                "#!/bin/sh\necho t > /tmp/hydo/api.session\n",
            ),
            (
                "checks/eventually_b",
                "#!/bin/sh\ncat /tmp/hydo/api.session\n",
            ),
        ]);
        let m = serde_json::json!({});
        let (info, warn) = check_lines(&m, d.path(), true, 10);
        assert_eq!(
            info,
            ["hydo-build: a power cut carries the files of /tmp/hydo that the test names into the recovery boot: /tmp/hydo/api.session (workload/first_a, checks/eventually_b)"]
        );
        assert!(warn.is_empty());
        let (info, warn) = check_lines(&m, d.path(), false, 9);
        assert!(info.is_empty());
        assert_eq!(warn.len(), 1);
        assert!(warn[0].starts_with("a power cut carries no file of /tmp/hydo into the recovery boot of an image of the fingerprint epoch 9, and the test names /tmp/hydo/api.session (workload/first_a, checks/eventually_b)"));
        assert!(warn[0].contains("guest.files_after_cut: true"));
        assert_eq!(
            key(&serde_json::json!({"guest": {"files_after_cut": true}})),
            Some(true)
        );
        assert_eq!(key(&m), None);
    }
}
