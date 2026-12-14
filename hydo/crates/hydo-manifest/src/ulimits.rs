//! A service's `ulimits:` (Milestone 428): the resource limits its process starts with, as
//! Compose's `ulimits:` gives a container's processes (ClickHouse's compose file asks for
//! `nofile` 262,144). Each limit is one number for the soft and the hard limit together, or a
//! mapping with `soft:` and `hard:`; -1 is no limit. The values are those of `setrlimit`, as
//! Docker passes them: bytes for the sizes.
//!
//! The host controller starts the service's process with busybox's `ulimit` before its `exec`
//! ([`shell`]), so every process the service starts has the limits. A service without the key
//! starts as before.

use serde_json::Value;

/// Each limit's name, busybox `ulimit`'s letter for it, and the unit of its value there in bytes
/// (512-byte blocks for `core` and `fsize`, KiB for the other sizes, 1 for counts and seconds).
pub const LIMITS: &[(&str, char, i64)] = &[
    ("as", 'v', 1024),
    ("core", 'c', 512),
    ("cpu", 't', 1),
    ("data", 'd', 1024),
    ("fsize", 'f', 512),
    ("locks", 'x', 1),
    ("memlock", 'l', 1024),
    ("msgqueue", 'q', 1),
    ("nice", 'e', 1),
    ("nofile", 'n', 1),
    ("nproc", 'u', 1),
    ("rss", 'm', 1024),
    ("rtprio", 'r', 1),
    ("sigpending", 'i', 1),
    ("stack", 's', 1024),
];

/// One limit: its name, its soft and its hard value (-1: no limit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limit {
    pub name: String,
    pub soft: i64,
    pub hard: i64,
}

fn names() -> String {
    LIMITS
        .iter()
        .map(|(n, _, _)| *n)
        .collect::<Vec<_>>()
        .join(", ")
}

fn number(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The limits of a `ulimits:` value, in its order; an error names what is wrong.
pub fn parse(v: &Value) -> Result<Vec<Limit>, String> {
    let Some(m) = v.as_object() else {
        return Err(format!(
            "ulimits: a mapping of limits ({}), each a number or soft: and hard:",
            names()
        ));
    };
    let mut out = Vec::new();
    for (name, x) in m {
        if !LIMITS.iter().any(|(n, _, _)| n == name) {
            return Err(format!(
                "ulimits: {name} is not a limit hydo sets (the limits: {})",
                names()
            ));
        }
        let (soft, hard) = match x {
            Value::Object(p) => {
                let get = |k: &str| p.get(k).and_then(number);
                if let Some(k) = p.keys().find(|k| *k != "soft" && *k != "hard") {
                    return Err(format!("ulimits: {name}: {k} is not soft: or hard:"));
                }
                match (get("soft"), get("hard")) {
                    (Some(s), Some(h)) => (s, h),
                    _ => {
                        return Err(format!(
                            "ulimits: {name}: give both soft: and hard:, each a whole number (-1: no limit)"
                        ))
                    }
                }
            }
            _ => match number(x) {
                Some(n) => (n, n),
                None => {
                    return Err(format!(
                        "ulimits: {name}: a whole number (-1: no limit), or soft: and hard:"
                    ))
                }
            },
        };
        if soft < -1 || hard < -1 {
            return Err(format!(
                "ulimits: {name}: a value is -1 (no limit) or 0 and more"
            ));
        }
        let over = |s: i64, h: i64| h != -1 && (s == -1 || s > h);
        if over(soft, hard) {
            return Err(format!(
                "ulimits: {name}: the soft limit {soft} is over the hard limit {hard}"
            ));
        }
        out.push(Limit {
            name: name.clone(),
            soft,
            hard,
        });
    }
    Ok(out)
}

fn value(v: i64, unit: i64) -> String {
    if v == -1 {
        "unlimited".into()
    } else {
        (v / unit).to_string()
    }
}

/// The shell text that sets `limits` before a service's `exec`: busybox `ulimit` with each
/// limit (both values at once, then the soft one when it is lower), and exit status 125 when
/// one cannot be set, so the service does not start without its limits, as a container would
/// not. "" for no limits.
pub fn shell(limits: &[Limit]) -> String {
    let mut parts = Vec::new();
    for l in limits {
        let Some((_, f, unit)) = LIMITS.iter().find(|(n, _, _)| *n == l.name) else {
            continue;
        };
        parts.push(format!("ulimit -{f} {}", value(l.hard, *unit)));
        if l.soft != l.hard {
            parts.push(format!("ulimit -S -{f} {}", value(l.soft, *unit)));
        }
    }
    if parts.is_empty() {
        return String::new();
    }
    format!("{{ {}; }} || exit 125; ", parts.join(" && "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compose_values_become_busybox_ulimit() {
        let l = parse(&json!({"nofile": 262144})).unwrap();
        assert_eq!(
            shell(&l),
            "{ ulimit -n 262144; } || exit 125; ",
            "one number: soft and hard"
        );
        let l = parse(&json!({"nofile": {"soft": 20000, "hard": "40000"}, "memlock": -1, "stack": 67108864, "core": 0}))
            .unwrap();
        assert_eq!(
            shell(&l),
            "{ ulimit -n 40000 && ulimit -S -n 20000 && ulimit -l unlimited && ulimit -s 65536 && ulimit -c 0; } || exit 125; "
        );
        assert_eq!(shell(&[]), "");
    }

    #[test]
    fn wrong_limits_are_refused_with_their_reason() {
        for (v, want) in [
            (json!([1]), "a mapping of limits"),
            (json!({"files": 10}), "files is not a limit"),
            (json!({"nofile": "many"}), "a whole number"),
            (json!({"nofile": {"soft": 1}}), "give both soft: and hard:"),
            (
                json!({"nofile": {"soft": 1, "hard": 2, "x": 3}}),
                "x is not soft: or hard:",
            ),
            (
                json!({"nofile": {"soft": 9, "hard": 2}}),
                "over the hard limit",
            ),
            (
                json!({"nofile": {"soft": -1, "hard": 2}}),
                "over the hard limit",
            ),
            (json!({"nofile": -2}), "-1 (no limit)"),
        ] {
            let e = parse(&v).unwrap_err();
            assert!(e.contains(want), "{v}: {e}");
        }
    }
}
