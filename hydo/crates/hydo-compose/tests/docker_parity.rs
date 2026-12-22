//! What Docker sets up in every container that the import carries over (Milestone 512,
//! tentative number): Compose's `sysctls:` become the service's `sysctls:`, `shm_size:` the size
//! of its `/dev/shm` tmpfs, and a service that runs as a user that is not root and listens on a
//! port below 1024 gives the system `guest.container_sysctls: true`, as Docker's
//! `net.ipv4.ip_unprivileged_port_start=0` lets LinkAce's Caddy listen on port 80 as www-data.

use crate::tmpdir::TmpDir;
use hydo_compose::registry::Registry;

struct Refuses;

impl Registry for Refuses {
    fn manifest(&mut self, _: &str, repo: &str, r: &str) -> Result<Vec<u8>, String> {
        Err(format!("no registry here: {repo}:{r}"))
    }
    fn blob(&mut self, _: &str, repo: &str, d: &str) -> Result<Vec<u8>, String> {
        Err(format!("no registry here: {repo}@{d}"))
    }
}

fn import(tag: &str, compose: &str) -> String {
    let d = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-compose-parity-{}-{tag}", std::process::id())),
    );
    std::fs::write(d.join("docker-compose.yml"), compose).unwrap();
    let a = vec![
        d.join("docker-compose.yml").display().to_string(),
        "--no-resolve".into(),
    ];
    assert_eq!(
        hydo_compose::main_with_clock(&a, &mut Refuses, Some(1797242400)),
        0
    );
    let y = std::fs::read_to_string(d.join("hydo.yaml")).unwrap();
    // the written file is a valid project
    hydo_manifest::from_embedded(&y, None).unwrap_or_else(|e| panic!("{e}\n{y}"));
    y
}

const WEB: &str = "services:
  web:
    image: caddy:2
    user: \"33\"
    ports: [\"80:80\"]
    shm_size: 1gb
    sysctls:
      - net.core.somaxconn=1024
      - net.ipv4.ping_group_range=0 1000
  db:
    image: postgres:17
    shm_size: 268435456
    sysctls:
      kernel.shmmax: 68719476736
";

#[test]
fn sysctls_shm_size_and_a_low_port_of_a_user() {
    let y = import("web", WEB);
    assert!(
        y.contains("  container_sysctls: true   # web runs as the user 33 and listens on port 80, below 1024, as Docker lets it"),
        "{y}"
    );
    assert!(
        y.contains("    sysctls: {net.core.somaxconn: 1024, net.ipv4.ping_group_range: \"0 1000\"}   # Compose's sysctls, written before the services start\n"),
        "{y}"
    );
    assert!(
        y.contains("    sysctls: {kernel.shmmax: 68719476736}   #"),
        "{y}"
    );
    assert!(y.contains("{tmpfs: true, dst: /dev/shm, size: 1g}"), "{y}");
    assert!(
        y.contains("{tmpfs: true, dst: /dev/shm, size: 256m}"),
        "{y}"
    );
    assert!(!y.contains("sysctls: set them"), "{y}");
    assert!(!y.contains("every image service gets a 64 MiB"), "{y}");
}

#[test]
fn no_key_for_root_a_high_port_or_the_services_own_value() {
    for (tag, c) in [
        ("root", "services:\n  web:\n    image: nginx:1\n    ports: [\"80:80\"]\n"),
        (
            "high",
            "services:\n  web:\n    image: nginx:1\n    user: \"101\"\n    ports: [\"8080:8080\"]\n",
        ),
        (
            "own",
            "services:\n  web:\n    image: nginx:1\n    user: \"101\"\n    ports: [\"80:80\"]\n    sysctls: {net.ipv4.ip_unprivileged_port_start: 0}\n",
        ),
    ] {
        let y = import(tag, c);
        assert!(!y.contains("container_sysctls"), "{tag}: {y}");
        assert!(y.contains("{tmpfs: true, dst: /dev/shm, size: 64m}"), "{tag}: {y}");
    }
}

#[test]
fn a_wrong_shm_size_or_sysctl_is_left_out_with_a_warning() {
    let y = import(
        "wrong",
        "services:\n  web:\n    image: nginx:1\n    shm_size: lots\n    sysctls: [\"nonsense\"]\n",
    );
    assert!(y.contains("{tmpfs: true, dst: /dev/shm, size: 64m}"), "{y}");
    assert!(!y.contains("    sysctls:"), "{y}");
    assert!(y.contains("shm_size: lots is not a size"), "{y}");
    assert!(y.contains("each entry of the list is name=value"), "{y}");
}
