//! What the import writes for NSQ's Compose file of the 0.6.0 trial (Milestone 363): the
//! workload's placeholder names `nsqd`, which takes the writes, not `nsqlookupd`, the first
//! service, which only tells the clients where `nsqd` is. Since Milestone 551 (tentative number) a
//! volume on `/data` is a folder of its own, as Docker's is, and no longer the data disk's root.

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
        std::env::temp_dir().join(format!("hydo-compose-ph-{}-{tag}", std::process::id())),
    );
    std::fs::write(d.join("docker-compose.yml"), compose).unwrap();
    let a = vec![
        d.join("docker-compose.yml").display().to_string(),
        "--no-resolve".into(),
    ];
    assert_eq!(
        hydo_compose::main_with_clock(&a, &mut Refuses, Some(1794096000)),
        0
    );
    std::fs::read_to_string(d.join("hydo.yaml")).unwrap()
}

/// nsq.io's Docker page, with `nsqd`'s data on a volume, as the trial ran it.
const NSQ: &str = "services:
  nsqlookupd:
    image: nsqio/nsq:v1.3.0
    command: /nsqlookupd
    ports: ['4160', '4161']
  nsqd:
    image: nsqio/nsq:v1.3.0
    command: /nsqd --lookupd-tcp-address=nsqlookupd:4160 --data-path=/data --mem-queue-size=0
    depends_on: [nsqlookupd]
    ports: ['4150', '4151']
    volumes: ['nsqd-data:/data']
  nsqadmin:
    image: nsqio/nsq:v1.3.0
    command: /nsqadmin --lookupd-http-address=nsqlookupd:4161
    depends_on: [nsqlookupd]
    ports: ['4171']
volumes:
  nsqd-data: {}
";

#[test]
fn the_placeholder_names_the_service_that_takes_the_writes() {
    let m = import("nsq", NSQ);
    assert!(
        m.contains("# TODO: one operation with item $i against nsqd (port 4150)"),
        "{m}"
    );
    assert!(!m.contains("against nsqlookupd"), "{m}");
}

/// Milestone 551 (tentative number): one service's volume on /data, with no other volume in the
/// file, is a folder of its own on the data disk. Before, the mount was left out, and the service
/// saw the data disk's root, with its lost+found and hydo's own folders (Dufs's `dufs-data:/data`,
/// bug campaign X: the file server listed them all).
#[test]
fn a_volume_on_data_is_a_folder_of_its_own() {
    let m = import("nsq-dirs", NSQ);
    assert!(m.contains("on /data"), "the import says why: {m}");
    assert!(m.contains("{src: /data/vol/nsqd-data, dst: /data}"), "{m}");
    assert!(m.contains("vol/nsqd-data"), "{m}");
    assert!(!m.contains("the mount was not added"), "{m}");
    let m = import(
        "files",
        "services:
  files:
    image: example/files:1
    command: [\"/data\", \"-A\"]
    ports: ['5000:5000']
    volumes:
      - files-data:/data
volumes:
  files-data:
",
    );
    assert!(m.contains("{src: /data/vol/files-data, dst: /data}"), "{m}");
    assert!(m.contains("dirs: [vol/files-data]"), "{m}");
    assert!(m.contains("a Compose volume is a folder of its own"), "{m}");
    // an anonymous volume on /data too
    let m = import(
        "anon",
        "services:
  app:
    image: example/app:1
    ports: ['8080']
    volumes: ['/data']
",
    );
    assert!(
        m.contains("{src: /data/vol/anon-app-data, dst: /data}"),
        "{m}"
    );
    assert!(!m.contains("the mount was not added"), "{m}");
}

/// An application whose database the Compose file lists first: the placeholder names the
/// application, which depends on the database.
#[test]
fn an_application_comes_before_its_database() {
    let m = import(
        "app",
        "services:
  db:
    image: postgres:16
    ports: ['5432']
    volumes: ['pg:/var/lib/postgresql/data']
  app:
    image: example/app:1
    ports: ['8080']
    depends_on: [db]
volumes:
  pg: {}
",
    );
    assert!(m.contains("against app (port 8080)"), "{m}");
    // the database's volume is mounted, so its folder stays
    assert!(m.contains("vol/pg"), "{m}");
}

/// Milestone 368 (the Typesense onboarding): a fixed `ipv4_address` that hydo's own order of
/// `addr:` gives the service too is kept without a word; another address is still named as
/// ignored, with the address the service gets.
#[test]
fn a_fixed_address_that_is_kept_says_nothing() {
    let d = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-compose-ipv4-{}", std::process::id())),
    );
    let compose = "services:
  ts1:
    image: typesense/typesense:30.1
    networks:
      tsnet:
        ipv4_address: 10.89.0.11
  ts2:
    image: typesense/typesense:30.1
    networks:
      tsnet:
        ipv4_address: 10.89.0.99
networks:
  tsnet: {}
";
    std::fs::write(d.join("docker-compose.yml"), compose).unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_hydo-compose"))
        .arg(d.join("docker-compose.yml"))
        .arg("--no-resolve")
        .env("HYDO_INIT_CLOCK_START", "2026-11-26")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(!err.contains("ipv4_address 10.89.0.11"), "{err}");
    assert!(
        err.contains("service ts2: ipv4_address 10.89.0.99 ignored; the service is at 10.89.0.12"),
        "{err}"
    );
}

/// ntfy's Compose file from its install page (Milestone 421): `user: UID:GID` is for the reader
/// to fill in, and the run without faults stopped on it.
const NTFY: &str = "services:
  ntfy:
    image: binwiederhier/ntfy:v2.11.0
    container_name: ntfy
    command:
      - serve
    environment:
      - TZ=UTC    # optional: set desired timezone
    user: UID:GID # optional: replace with your own user/group or uid/gid
    volumes:
      - /var/cache/ntfy:/var/cache/ntfy
      - /etc/ntfy:/etc/ntfy
    ports:
      - 80:80
    restart: unless-stopped
";

#[test]
fn a_user_placeholder_is_left_out_with_a_note() {
    let y = import("ntfy", NTFY);
    assert!(!y.contains("    user:"), "{y}");
    assert!(
        y.contains("user \"UID:GID\" is a placeholder for the reader to fill in"),
        "{y}"
    );
    // the same with the variables Compose takes from the shell, which are not set here
    let y = import(
        "ntfy-env",
        &NTFY.replace("user: UID:GID", "user: \"${UID}:${GID}\""),
    );
    assert!(!y.contains("    user:"), "{y}");
    assert!(
        y.contains("user \":\" has an empty part, from a variable such as ${UID}"),
        "{y}"
    );
    // a real user stays
    let y = import(
        "ntfy-1000",
        &NTFY.replace("user: UID:GID", "user: \"1000:1000\""),
    );
    assert!(y.contains("    user: \"1000:1000\""), "{y}");
    let y = import(
        "ntfy-default",
        &NTFY.replace("user: UID:GID", "user: \"${UID:-1000}:${GID:-1000}\""),
    );
    assert!(y.contains("    user: \"1000:1000\""), "{y}");
}

#[test]
fn what_a_user_placeholder_is() {
    use hydo_compose::user_placeholder as p;
    for u in [
        "",
        ":",
        "UID:GID",
        "PUID:PGID",
        "MY_UID",
        "1000:",
        ":1000",
        "USER",
    ] {
        assert!(p(u), "{u:?}");
    }
    for u in [
        "1000",
        "1000:1000",
        "root",
        "ntfy",
        "nobody:nogroup",
        "app:APP",
        "0:0",
    ] {
        assert!(!p(u), "{u:?}");
    }
}
