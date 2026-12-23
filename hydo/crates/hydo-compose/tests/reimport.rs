//! Milestone 483: a second import of a changed Compose file keeps the person's edits of
//! hydo.yaml and takes the Compose file's changes; edits that meet a change of the import are
//! conflicts with both versions in the file; a manifest without the record of its import is
//! not overwritten.

use crate::tmpdir::TmpDir;
use hydo_compose::registry::Registry;
use std::path::Path;

struct Refuses;

impl Registry for Refuses {
    fn manifest(&mut self, _: &str, repo: &str, r: &str) -> Result<Vec<u8>, String> {
        Err(format!("no registry here: {repo}:{r}"))
    }
    fn blob(&mut self, _: &str, repo: &str, d: &str) -> Result<Vec<u8>, String> {
        Err(format!("no registry here: {repo}@{d}"))
    }
}

const COMPOSE: &str = "services:
  web:
    image: nginx:1.27
    ports: [\"8080:80\"]
    depends_on: [db]
  db:
    image: postgres:16
    environment:
      POSTGRES_PASSWORD: pw
    volumes:
      - db-data:/var/lib/postgresql/data
  cache:
    image: redis:7.2.4
volumes:
  db-data:
";

fn dir(tag: &str, compose: &str) -> TmpDir {
    let d = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-compose-ri-{}-{tag}", std::process::id())),
    );
    std::fs::write(d.join("docker-compose.yml"), compose).unwrap();
    d
}

fn import(d: &Path, extra: &[&str]) -> i32 {
    let mut a = vec![
        d.join("docker-compose.yml").display().to_string(),
        "--no-resolve".into(),
        "--name".into(),
        "shop".into(),
    ];
    a.extend(extra.iter().map(|x| x.to_string()));
    hydo_compose::main_with_clock(&a, &mut Refuses, Some(1794096000))
}

fn read(d: &Path) -> String {
    std::fs::read_to_string(d.join("hydo.yaml")).unwrap()
}

fn edit(d: &Path, pairs: &[(&str, &str)]) {
    let mut m = read(d);
    for (a, b) in pairs {
        assert!(m.contains(a), "the manifest has no {a:?}:\n{m}");
        m = m.replacen(a, b, 1);
    }
    std::fs::write(d.join("hydo.yaml"), m).unwrap();
}

/// The lines of one service's entry.
fn service(m: &str, name: &str) -> String {
    m.lines()
        .skip_while(|l| *l != format!("  - name: {name}"))
        .take_while(|l| *l == format!("  - name: {name}") || l.starts_with("    "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The manifest reads, and passes the check of its data (without `workload.run`, which a
/// `test:` section's commands fill in at load, with one).
fn valid(m: &str) {
    let mut v = hydo_manifest::yaml::parse_yaml(m, "hydo.yaml").unwrap();
    if v["workload"].get("run").is_none() {
        v["workload"]["run"] = "true".into();
    }
    hydo_manifest::validate_data(&mut v).unwrap();
}

/// The edits a person makes after the first import (the user's list: ready checks, `test:`,
/// `faults:`, guest keys, `writable:`, the `/etc/hosts` text, the workload and the checks).
const EDITS: &[(&str, &str)] = &[
    (
        "    ready: \"nc -z -w 2 10.89.0.11 80\"",
        "    ready: \"wget -q -O /dev/null http://web/healthz\"   # mine: the page, not the port",
    ),
    (
        "  ram_mib: 1024   # a guess: 800 MiB for the services and the kernel; raise it if a service runs out",
        "  ram_mib: 2048   # mine\n  faults_file: true",
    ),
    ("      10.89.0.12 db\n", "      10.89.0.12 db postgres\n"),
    (
        "    addr: 10.89.0.12\n    ready: \"true\"",
        "    addr: 10.89.0.12\n    ready: \"pg_isready -h db\"\n    writable: overlay",
    ),
    (
        "faults: [kill, pause, network, oneway, cut, clock, disk]",
        "faults: [kill, pause, network]",
    ),
    (
        "invariants:\n  - id: todo.acked_operations_survive\n    msg: TODO every acknowledged operation is still there at the end\n    cmd: |\n      echo \"TODO: write the invariants (hydo.yaml)\"; exit 2\n",
        "invariants:\n  - id: shop.orders_kept\n    msg: every acknowledged order is in the database\n    cmd: |\n      test -s $HYDO_ACKED\n\ntest:\n  parallel: 2\n",
    ),
];

#[test]
fn edits_stay_and_compose_changes_come_in() {
    let d = dir("keep", COMPOSE);
    assert_eq!(import(&d, &[]), 0);
    let first = read(&d);
    assert_eq!(
        std::fs::read_to_string(d.join(".hydo.yaml.generated")).unwrap(),
        first,
        "the record is the import's text"
    );
    edit(&d, EDITS);
    // the guide says: delete workload.run (keep steps and timeout)
    let m = read(&d);
    let a = m.find("  run: |").unwrap();
    let b = m[a..].find("  timeout:").unwrap() + a;
    std::fs::write(d.join("hydo.yaml"), format!("{}{}", &m[..a], &m[b..])).unwrap();
    // a new mount, a new service and another environment value in the Compose file
    let changed = COMPOSE
        .replace(
            "  cache:\n    image: redis:7.2.4\n",
            "  cache:\n    image: redis:7.2.4\n    volumes:\n      - cache-data:/data\n  worker:\n    image: busybox:1.36\n    command: sleep 1000000\n    depends_on: [cache]\n",
        )
        .replace("POSTGRES_PASSWORD: pw", "POSTGRES_PASSWORD: pw2")
        .replace("  db-data:\n", "  db-data:\n  cache-data:\n");
    std::fs::write(d.join("docker-compose.yml"), changed).unwrap();
    assert_eq!(import(&d, &[]), 0);
    let m = read(&d);
    assert!(!m.contains("<<<<<<<"), "{m}");
    // every edit is still there
    assert!(m.contains("    ready: \"wget -q -O /dev/null http://web/healthz\"   # mine: the page, not the port"), "{m}");
    assert!(
        m.contains("  ram_mib: 2048   # mine\n  faults_file: true"),
        "{m}"
    );
    assert!(m.contains("faults: [kill, pause, network]\n"), "{m}");
    assert!(m.contains("  - id: shop.orders_kept"), "{m}");
    assert!(!m.contains("todo.acked_operations_survive"), "{m}");
    assert!(m.contains("\ntest:\n  parallel: 2\n"), "{m}");
    assert!(
        !m.contains("  run: |"),
        "the deleted workload.run stays deleted:\n{m}"
    );
    let db = service(&m, "db");
    assert!(
        db.contains("    ready: \"pg_isready -h db\"\n    writable: overlay"),
        "{db}"
    );
    // every change of the Compose file is there
    assert!(db.contains("POSTGRES_PASSWORD: \"pw2\""), "{db}");
    let cache = service(&m, "cache");
    assert!(cache.contains("dst: /data"), "{cache}");
    assert!(m.contains("  - name: worker"), "{m}");
    assert!(m.contains("cache-data"), "{m}");
    // the hosts text has the person's alias and the new service's line
    assert!(m.contains("      10.89.0.12 db postgres\n"), "{m}");
    assert!(m.contains(" worker\n"), "{m}");
    valid(&m);
    // the record is the new import
    let rec = std::fs::read_to_string(d.join(".hydo.yaml.generated")).unwrap();
    assert!(rec.contains("  - name: worker") && rec.contains("TODO"));
    // a third import with no change of the Compose file changes nothing
    assert_eq!(import(&d, &[]), 0);
    assert_eq!(read(&d), m);
}

#[test]
fn a_service_removed_from_compose_goes_unless_edited() {
    let d = dir("removed", COMPOSE);
    assert_eq!(import(&d, &[]), 0);
    edit(&d, &EDITS[..3]);
    let gone = COMPOSE.replace("  cache:\n    image: redis:7.2.4\n", "");
    std::fs::write(d.join("docker-compose.yml"), &gone).unwrap();
    assert_eq!(import(&d, &[]), 0);
    let m = read(&d);
    assert!(!m.contains("- name: cache"), "{m}");
    assert!(
        !m.contains(" cache\n"),
        "the hosts line of cache goes:\n{m}"
    );
    assert!(m.contains("      10.89.0.12 db postgres\n"), "{m}");
    assert!(m.contains("http://web/healthz"), "{m}");
    valid(&m);

    // an edited service that the Compose file no longer has: a conflict, the edit stays
    let d = dir("removed-edited", COMPOSE);
    assert_eq!(import(&d, &[]), 0);
    let m = read(&d);
    let at = m.find("  - name: cache").unwrap();
    let rest = m[at..].replacen("    ready: \"true\"", "    ready: \"redis-cli ping\"", 1);
    std::fs::write(d.join("hydo.yaml"), format!("{}{rest}", &m[..at])).unwrap();
    std::fs::write(d.join("docker-compose.yml"), &gone).unwrap();
    assert_eq!(import(&d, &[]), 2);
    let m = read(&d);
    assert!(
        m.contains("<<<<<<< your hydo.yaml (services[cache])"),
        "{m}"
    );
    assert!(m.contains("redis-cli ping"), "{m}");
    // a file with conflicts is not merged again until they are resolved
    assert_eq!(import(&d, &[]), 2);
    assert_eq!(read(&d), m);
    let e = hydo_manifest::yaml::parse_yaml(&m, "hydo.yaml").unwrap_err();
    assert!(e.message.contains("conflict"), "{}", e.message);
}

#[test]
fn an_edit_that_meets_a_change_is_a_conflict_with_both_sides() {
    let d = dir("conflict", COMPOSE);
    assert_eq!(import(&d, &[]), 0);
    edit(&d, &EDITS[..2]);
    // the port changes, so the import's readiness check of web changes too
    std::fs::write(
        d.join("docker-compose.yml"),
        COMPOSE.replace("\"8080:80\"", "\"8080:81\""),
    )
    .unwrap();
    assert_eq!(import(&d, &[]), 2);
    let m = read(&d);
    let web = service(&m, "web");
    assert!(web.contains("    port: 81"), "{web}");
    let want = "<<<<<<< your hydo.yaml (services[web].ready)
    ready: \"wget -q -O /dev/null http://web/healthz\"   # mine: the page, not the port
=======
    ready: \"nc -z -w 2 10.89.0.11 81\"
>>>>>>> the new import (hydo-compose)
";
    assert!(m.contains(want), "{m}");
    // the edit of guest is kept: it met no change
    assert!(
        m.contains("  ram_mib: 2048   # mine\n  faults_file: true"),
        "{m}"
    );
    // resolved by keeping one side: the next import merges again
    let fixed = m.replace(
        "<<<<<<< your hydo.yaml (services[web].ready)\n    ready: \"wget -q -O /dev/null http://web/healthz\"   # mine: the page, not the port\n=======\n",
        "",
    ).replace("    ready: \"nc -z -w 2 10.89.0.11 81\"\n>>>>>>> the new import (hydo-compose)\n", "    ready: \"wget -q -O /dev/null http://web:81/healthz\"\n");
    std::fs::write(d.join("hydo.yaml"), &fixed).unwrap();
    valid(&fixed);
    assert_eq!(import(&d, &[]), 0);
    assert_eq!(read(&d), fixed);
}

#[test]
fn a_manifest_without_a_record_is_not_overwritten() {
    let d = dir("norecord", COMPOSE);
    assert_eq!(import(&d, &[]), 0);
    let base = read(&d);
    std::fs::write(d.join("base.yaml"), &base).unwrap();
    edit(&d, EDITS);
    let edited = read(&d);
    // an import by hydo 0.13 or older wrote no record
    std::fs::remove_file(d.join(".hydo.yaml.generated")).unwrap();
    std::fs::write(
        d.join("docker-compose.yml"),
        COMPOSE.replace("POSTGRES_PASSWORD: pw", "POSTGRES_PASSWORD: pw2"),
    )
    .unwrap();
    assert_eq!(import(&d, &[]), 2);
    assert_eq!(read(&d), edited);
    assert!(!d.join(".hydo.yaml.generated").exists());
    // --base names the earlier import's file
    let b = d.join("base.yaml").display().to_string();
    assert_eq!(import(&d, &["--base", &b]), 0);
    let m = read(&d);
    assert!(m.contains("http://web/healthz") && m.contains("POSTGRES_PASSWORD: \"pw2\""));
    // --replace writes the import and keeps the earlier file
    assert_eq!(import(&d, &["--replace"]), 0);
    assert_eq!(
        read(&d),
        std::fs::read_to_string(d.join(".hydo.yaml.generated")).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(d.join("hydo.yaml.before-import")).unwrap(),
        m
    );
}

#[test]
fn the_skeleton_of_hydo_init_is_replaced() {
    let d = dir("skeleton", COMPOSE);
    let skel = "# hydo plan for shop, written by `hydo init`. Fill in every TODO\nname: shop\nservices: []                     # TODO one entry per long-running process\nfaults: [kill]\n";
    std::fs::write(d.join("hydo.yaml"), skel).unwrap();
    assert_eq!(import(&d, &[]), 0);
    assert!(read(&d).contains("  - name: web"));
    assert_eq!(
        std::fs::read_to_string(d.join("hydo.yaml.before-import")).unwrap(),
        skel
    );
    // a file that has services is a person's: not replaced without --base or --replace
    let d = dir("own", COMPOSE);
    let own = "name: shop\nservices:\n  - name: a\n    cmd: [sleep, \"1\"]\n";
    std::fs::write(d.join("hydo.yaml"), own).unwrap();
    assert_eq!(import(&d, &[]), 2);
    assert_eq!(read(&d), own);
}
