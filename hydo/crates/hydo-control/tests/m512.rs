//! Milestone 512 (tentative number): Docker's two network settings in every service's network
//! namespace (`guest.container_sysctls`), and a service's own `sysctls:`. Without the keys the
//! commands are the ones before, so no recorded transcript moves.

use crate::support::{self, Item};
use hydo_agent_proto::msg::Command;
use hydo_control::Plan;

fn manifest(network: &str, guest: &str, svc: &str) -> String {
    let net = if network.is_empty() {
        "127.0.0"
    } else {
        "10.89.0"
    };
    format!(
        "name: m512-test
{network}services:
  - name: n1
    cmd: node 1
    ready: ping 1
    port: 80
    addr: {net}.11
{svc}  - name: n2
    cmd: node 2
    ready: ping 2
    port: 81
    addr: {net}.12
{guest}workload:
  steps: 2
  run: client
invariants:
  - id: all.done
    final: true
    cmd: final-check
"
    )
}

fn plan_of(text: &str) -> Plan {
    let m = hydo_manifest::from_embedded(text, None)
        .unwrap_or_else(|e| panic!("the manifest: {e}\n{text}"));
    Plan::from_manifest(&m).unwrap()
}

/// Every `Run` of the boot that writes a kernel setting: (its shell text, its namespace).
fn writes(p: &Plan) -> Vec<(String, Option<String>)> {
    let b = support::boot(p, "m512").unwrap();
    b.boot
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Send {
                cmd: Command::Run(r),
                ..
            } if r
                .argv
                .join(" ")
                .contains("/proc/sys/net/ipv4/ip_unprivileged_port_start")
                || r.argv.join(" ").contains("/proc/sys/kernel/")
                || r.argv.join(" ").contains("somaxconn") =>
            {
                Some((r.argv.join(" "), r.netns.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn bridge_namespaces_get_dockers_settings_with_the_key_only() {
    let bridge = "network: bridge\n";
    // no key: the plan leaves it to the image's epoch, and nothing is written
    for guest in ["", "guest:\n  container_sysctls: false\n"] {
        let p = plan_of(&manifest(bridge, guest, ""));
        assert!(writes(&p).is_empty(), "{guest}");
    }
    let p = plan_of(&manifest(bridge, "guest:\n  container_sysctls: true\n", ""));
    assert_eq!(p.container_sysctls, Some(true));
    let w = writes(&p);
    assert_eq!(w.len(), 2, "{w:?}");
    for (i, (text, ns)) in w.iter().enumerate() {
        let svc = ["n1", "n2"][i];
        assert!(
            ns.as_deref()
                .is_some_and(|n| n.ends_with(&format!("/ns/{svc}"))),
            "{ns:?}"
        );
        assert!(
            text.contains("echo '0' > '/proc/sys/net/ipv4/ip_unprivileged_port_start'"),
            "{text}"
        );
        assert!(
            text.contains("echo '0 2147483647' > '/proc/sys/net/ipv4/ping_group_range'"),
            "{text}"
        );
    }
}

#[test]
fn a_services_own_settings_net_in_its_namespace_the_rest_in_the_guests() {
    let p = plan_of(&manifest(
        "network: bridge\n",
        "",
        "    sysctls: {net.core.somaxconn: 4096, kernel.shmmax: 68719476736}\n",
    ));
    let w = writes(&p);
    assert_eq!(w.len(), 2, "{w:?}");
    // n1's namespace: its net. setting alone (no Docker defaults without the key)
    assert!(
        w[0].1.as_deref().is_some_and(|n| n.ends_with("/ns/n1")),
        "{w:?}"
    );
    assert!(
        w[0].0
            .contains("echo '4096' > '/proc/sys/net/core/somaxconn'"),
        "{w:?}"
    );
    assert!(!w[0].0.contains("ip_unprivileged_port_start"), "{w:?}");
    // the guest's own namespace: the setting that no network namespace has
    assert_eq!(w[1].1, None, "{w:?}");
    assert!(w[1].0.contains("> '/proc/sys/kernel/shmmax'"), "{w:?}");
    assert!(!w[1].0.contains("somaxconn"), "{w:?}");
}

#[test]
fn loopback_writes_everything_in_the_guests_namespace() {
    let p = plan_of(&manifest(
        "",
        "guest:\n  container_sysctls: true\n",
        "    sysctls: {net.core.somaxconn: 4096}\n",
    ));
    let w = writes(&p);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].1, None);
    let t = &w[0].0;
    let (a, b) = (
        t.find("ip_unprivileged_port_start").unwrap(),
        t.find("somaxconn").unwrap(),
    );
    assert!(
        a < b,
        "Docker's settings first, the service's own after them: {t}"
    );
}

#[test]
fn a_refused_setting_ends_the_boot_with_an_error() {
    for (network, want) in [
        ("network: bridge\n", "service network setup failed"),
        ("", "kernel settings failed"),
    ] {
        let p = plan_of(&manifest(
            network,
            "",
            "    sysctls: {net.core.somaxconn: 999999999}\n",
        ));
        let e = support::boot(&p, "m512").err().expect("a failed boot");
        assert!(e.contains(want), "{network}: {e}");
    }
}
