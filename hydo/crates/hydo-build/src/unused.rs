//! Known large parts of images that a server does not run (Milestone 485). The official MySQL
//! 8.4 image is a tree of 787 MiB, and 491 MiB of it is MySQL Shell (`/usr/lib/mysqlsh`
//! and `/usr/bin/mysqlsh`), an interactive client that neither `mysqld` nor the image's
//! entrypoint runs. On the Mac engine the root lives in guest RAM, so such a part costs guest
//! RAM and boot time in every run; on hvx it costs disk. `drop:` leaves it out of the tree
//! without a derived image (Milestone 434).
//!
//! The parts are data ([`PARTS`]): each names its paths, what it is, and the programs whose use
//! in `hydo.yaml` means the part is needed after all. `hydo build --check` (and the build) names
//! each part of at least [`MIN_MIB`] MiB in an image service's tree, with its size and the
//! `drop:` entry that leaves it out. The sizes come from the layers' members, kept in the build
//! folder by the layers' digests ([`crate::oci::Image::parts_bytes`]).

use crate::oci::OciService;
use serde_json::Value;

/// One known part of images that a server does not run.
pub struct Part {
    /// Its absolute paths in the image.
    pub paths: &'static [&'static str],
    /// What it is, in words.
    pub what: &'static str,
    /// Programs of the part: a manifest that names one of them uses the part.
    pub programs: &'static [&'static str],
}

/// The known parts. Keep the list small and factual: a part belongs here only when a server
/// never runs it and it was measured large in a real image.
pub const PARTS: &[Part] = &[
    Part {
        paths: &["/usr/lib/mysqlsh", "/usr/bin/mysqlsh"],
        what: "MySQL Shell, an interactive client that the MySQL server and the image's \
               entrypoint do not run",
        programs: &["mysqlsh"],
    },
    Part {
        paths: &["/usr/include"],
        what: "C and C++ headers, which only a compiler reads",
        programs: &["gcc", "g++", "cc", "c++", "clang", "make", "cmake"],
    },
    Part {
        paths: &["/usr/share/doc", "/usr/share/man", "/usr/share/info"],
        what: "documentation and manual pages",
        programs: &["man", "info"],
    },
];

/// The least size of a part that is named, in MiB.
pub const MIN_MIB: u64 = 32;

/// Whether the manifest names `prog` as a word anywhere in its strings (a command, `ready:`, a
/// check).
fn names_program(m: &Value, prog: &str) -> bool {
    match m {
        Value::String(s) => s
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '_' || c == '-'))
            .any(|w| w == prog),
        Value::Array(a) => a.iter().any(|v| names_program(v, prog)),
        Value::Object(o) => o.values().any(|v| names_program(v, prog)),
        _ => false,
    }
}

/// One warning per image tree and known part of at least [`MIN_MIB`] MiB in it.
pub fn warnings(oci: &[OciService], m: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for o in oci {
        let key = o.tree_key();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        let names: Vec<String> = {
            let mut v: Vec<String> = Vec::new();
            for x in oci.iter().filter(|x| x.tree_key() == key) {
                if !v.contains(&x.service) {
                    v.push(x.service.clone());
                }
            }
            v
        };
        // every part's paths in one reading of the layers
        let all: Vec<&str> = PARTS.iter().flat_map(|p| p.paths.iter().copied()).collect();
        let Ok((sizes, tree)) = o.img.parts_bytes(&o.drop, &all) else {
            continue;
        };
        let mut at = 0;
        for part in PARTS {
            let sizes = &sizes[at..at + part.paths.len()];
            at += part.paths.len();
            if part.programs.iter().any(|p| names_program(m, p)) {
                continue;
            }
            // a path in `drop:` (or under one) counts nothing
            let mib = sizes.iter().sum::<u64>() >> 20;
            if mib < MIN_MIB {
                continue;
            }
            let present: Vec<&str> = part
                .paths
                .iter()
                .zip(sizes)
                .filter(|(_, n)| **n > 0)
                .map(|(p, _)| *p)
                .collect();
            let mut drop: Vec<String> = o.drop.clone();
            drop.extend(present.iter().map(|p| p.to_string()));
            out.push(format!(
                "services: {}: the image carries {}: {}, {mib} MiB of its {} MiB tree. On the \
                 Mac engine the root lives in guest RAM, and on hvx it takes disk, in every run. \
                 Leave it out with `drop: [{}]` on the service (MANIFEST.md, \"Paths left out of \
                 an image\"), unless a command runs {}",
                names.join(", "),
                part.what,
                present.join(" and "),
                tree >> 20,
                drop.join(", "),
                part.programs.join(" or ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_as_a_word_of_the_manifest() {
        let m = serde_json::json!({"services": [{"name": "db",
            "ready": "timeout 5 hydo-oci db mysqladmin ping"}],
            "workload": {"run": "/bin/load --cc=gcc-12"}});
        assert!(!names_program(&m, "mysqlsh"));
        assert!(!names_program(&m, "gcc"), "gcc-12 is another word");
        assert!(names_program(&m, "mysqladmin"));
        let m = serde_json::json!({"checks": [{"run": "hydo-oci db mysqlsh --sql -e 'select 1'"}]});
        assert!(names_program(&m, "mysqlsh"));
    }

    #[test]
    fn the_parts_are_absolute_paths_with_programs() {
        for p in PARTS {
            assert!(!p.paths.is_empty() && !p.programs.is_empty(), "{}", p.what);
            for x in p.paths {
                assert!(x.starts_with('/') && !x.ends_with('/'), "{x}");
            }
        }
    }
}
