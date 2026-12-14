//! Compose's `ulimits:` (Milestone 428): the import writes them as hydo.yaml's `ulimits:`, which
//! the host controller sets before the service starts. Plausible's ClickHouse asks for `nofile`
//! 262,144; a limit hydo does not set is left out with a warning.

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
        std::env::temp_dir().join(format!("hydo-compose-ulimits-{}-{tag}", std::process::id())),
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
    std::fs::read_to_string(d.join("hydo.yaml")).unwrap()
}

/// Plausible CE's compose.yml for ClickHouse, with a second limit of each form.
const CLICKHOUSE: &str = "services:
  plausible_events_db:
    image: clickhouse/clickhouse-server:24.12-alpine
    restart: always
    ulimits:
      nofile:
        soft: 262144
        hard: 262144
      nproc: 65535
      memlock: {soft: 1024, hard: -1}
      rttime: 10
";

#[test]
fn compose_ulimits_become_the_services_ulimits() {
    let y = import("clickhouse", CLICKHOUSE);
    assert!(
        y.contains(
            "    ulimits: {nofile: 262144, nproc: 65535, memlock: {soft: 1024, hard: -1}}   # Compose's ulimits, set before the service starts\n"
        ),
        "{y}"
    );
    assert!(y.contains("rttime is not a limit hydo sets"), "{y}");
    // the written file is a valid project, and its limits are set so
    hydo_manifest::from_embedded(&y, None).unwrap_or_else(|e| panic!("{e}\n{y}"));
    let l = hydo_manifest::ulimits::parse(&serde_json::json!({
        "nofile": 262144, "nproc": 65535, "memlock": {"soft": 1024, "hard": -1}
    }))
    .unwrap();
    assert_eq!(
        hydo_manifest::ulimits::shell(&l),
        "{ ulimit -n 262144 && ulimit -u 65535 && ulimit -l unlimited && ulimit -S -l 1; } || exit 125; "
    );
}
