//! A service's `sysctls:` and `guest.container_sysctls` (Milestone 512, tentative number): the
//! kernel settings that a container runtime writes before a container starts.
//!
//! Docker writes two settings into every container's network namespace
//! ([`CONTAINER_DEFAULTS`]): `net.ipv4.ip_unprivileged_port_start=0`, so a program that runs as a
//! user that is not root may listen on a port below 1024, and `net.ipv4.ping_group_range=0
//! 2147483647`, so every user may send ICMP echo requests. Compose's `sysctls:` adds the
//! container's own. The host controller writes them with [`shell`] before the services start: a
//! `net.` setting in the service's own network namespace with `network: bridge`, every other one
//! (and every one with `network: loopback`) in the guest's, which the services share.

use serde_json::Value;

/// The settings that Docker writes into every container's network namespace, in its order.
pub const CONTAINER_DEFAULTS: &[(&str, &str)] = &[
    ("net.ipv4.ip_unprivileged_port_start", "0"),
    ("net.ipv4.ping_group_range", "0 2147483647"),
];

/// One setting: its name as `sysctl` writes it, and its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub value: String,
}

impl Setting {
    pub fn new(name: &str, value: &str) -> Setting {
        Setting {
            name: name.to_string(),
            value: value.to_string(),
        }
    }

    /// Whether the setting belongs to a network namespace (`net.`), so that each service's
    /// namespace has its own.
    pub fn per_network(&self) -> bool {
        self.name.starts_with("net.") || self.name.starts_with("net/")
    }

    /// The setting's file under `/proc/sys`, as `sysctl` finds it: a name with a `/` is a path,
    /// else every `.` separates two parts.
    pub fn path(&self) -> String {
        if self.name.contains('/') {
            format!("/proc/sys/{}", self.name)
        } else {
            format!("/proc/sys/{}", self.name.replace('.', "/"))
        }
    }
}

/// The settings of the container defaults ([`CONTAINER_DEFAULTS`]).
pub fn container_defaults() -> Vec<Setting> {
    CONTAINER_DEFAULTS
        .iter()
        .map(|(n, v)| Setting::new(n, v))
        .collect()
}

fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with(['.', '/'])
        && !n.ends_with(['.', '/'])
        && !n.contains("..")
        && !n.contains("//")
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '+'))
}

/// The settings of a `sysctls:` value, in its order: a mapping of names to values, or Compose's
/// list of `name=value` strings. An error names what is wrong.
pub fn parse(v: &Value) -> Result<Vec<Setting>, String> {
    let pairs: Vec<(String, Value)> = match v {
        Value::Object(m) => m.iter().map(|(k, x)| (k.clone(), x.clone())).collect(),
        Value::Array(a) => {
            let mut out = Vec::new();
            for x in a {
                let Some((k, val)) = x.as_str().and_then(|s| s.split_once('=')) else {
                    return Err(format!(
                        "sysctls: each entry of the list is name=value (got {x})"
                    ));
                };
                out.push((k.trim().to_string(), Value::String(val.trim().to_string())));
            }
            out
        }
        _ => {
            return Err(
                "sysctls: a mapping of kernel settings to values (net.core.somaxconn: 1024)"
                    .to_string(),
            )
        }
    };
    let mut out = Vec::new();
    for (name, x) in pairs {
        if !name_ok(&name) {
            return Err(format!(
                "sysctls: {name:?} is not the name of a kernel setting (letters, digits, '_', '-', '+', and '.' or '/' between the parts, as net.core.somaxconn)"
            ));
        }
        let value = match &x {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => (*b as u8).to_string(),
            _ => {
                return Err(format!(
                    "sysctls: {name}: a value is a number or a text (got {x})"
                ))
            }
        };
        if value.contains(['\n', '\r', '\0']) || value.trim().is_empty() {
            return Err(format!(
                "sysctls: {name}: a value is one line that is not empty"
            ));
        }
        out.push(Setting { name, value });
    }
    Ok(out)
}

fn shq(x: &str) -> String {
    format!("'{}'", x.replace('\'', "'\\''"))
}

/// The shell text that writes `settings` in order (busybox `sh`): a setting whose file the
/// guest kernel lacks is left out with a line that says so, and a write that the kernel refuses
/// ends the text with status 1 and a line that names the setting.
pub fn shell(settings: &[Setting]) -> String {
    let mut out = String::new();
    for s in settings {
        let p = s.path();
        out.push_str(&format!(
            "if [ -e {p} ]; then echo {v} > {p} || {{ echo {fail}; exit 1; }}; else echo {miss}; fi\n",
            p = shq(&p),
            v = shq(&s.value),
            fail = shq(&format!(
                "sysctl {}={}: the guest kernel refused the value",
                s.name, s.value
            )),
            miss = shq(&format!(
                "sysctl {}: the guest kernel has no such setting, left out",
                s.name
            )),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_mapping_and_composes_list() {
        let m =
            parse(&json!({"net.core.somaxconn": 1024, "kernel.shmmax": "68719476736"})).unwrap();
        assert_eq!(
            m,
            vec![
                Setting::new("net.core.somaxconn", "1024"),
                Setting::new("kernel.shmmax", "68719476736")
            ]
        );
        let l = parse(&json!([
            "net.ipv4.tcp_syncookies=0",
            "net.ipv4.ping_group_range=0 1"
        ]))
        .unwrap();
        assert_eq!(l[1], Setting::new("net.ipv4.ping_group_range", "0 1"));
        assert!(l[0].per_network() && !m[1].per_network());
    }

    #[test]
    fn wrong_values_are_named() {
        for (v, want) in [
            (json!("x"), "a mapping"),
            (json!(["a"]), "name=value"),
            (json!({"../x": 1}), "not the name"),
            (json!({"net.a b": 1}), "not the name"),
            (json!({"net.x": [1]}), "a number or a text"),
            (json!({"net.x": "1\n2"}), "one line"),
            (json!({"net.x": ""}), "one line"),
        ] {
            let e = parse(&v).unwrap_err();
            assert!(e.contains(want), "{v}: {e}");
        }
    }

    #[test]
    fn paths_as_sysctl_finds_them() {
        assert_eq!(
            Setting::new("net.ipv4.ip_unprivileged_port_start", "0").path(),
            "/proc/sys/net/ipv4/ip_unprivileged_port_start"
        );
        assert_eq!(
            Setting::new("net/ipv4/conf/eth0.1/forwarding", "1").path(),
            "/proc/sys/net/ipv4/conf/eth0.1/forwarding"
        );
    }

    #[test]
    fn the_shell_writes_each_and_names_a_missing_one() {
        let t = shell(&container_defaults());
        assert_eq!(
            t,
            "if [ -e '/proc/sys/net/ipv4/ip_unprivileged_port_start' ]; then echo '0' > '/proc/sys/net/ipv4/ip_unprivileged_port_start' || { echo 'sysctl net.ipv4.ip_unprivileged_port_start=0: the guest kernel refused the value'; exit 1; }; else echo 'sysctl net.ipv4.ip_unprivileged_port_start: the guest kernel has no such setting, left out'; fi\n\
             if [ -e '/proc/sys/net/ipv4/ping_group_range' ]; then echo '0 2147483647' > '/proc/sys/net/ipv4/ping_group_range' || { echo 'sysctl net.ipv4.ping_group_range=0 2147483647: the guest kernel refused the value'; exit 1; }; else echo 'sysctl net.ipv4.ping_group_range: the guest kernel has no such setting, left out'; fi\n"
        );
        assert_eq!(
            shell(&[Setting::new("a.b", "it's")])
                .matches("'it'\\''s'")
                .count(),
            1
        );
    }
}
