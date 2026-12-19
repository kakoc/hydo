//! Milestone 435: the import starts what Docker starts. Rocket.Chat's own Compose files have no
//! `depends_on`: the import started `rocketchat` first and MongoDB only after `rocketchat` was
//! ready, made the two one-shot MongoDB containers into servers with a port check, and left
//! `guest.cpu: v3` commented out (open item 236). Now a service without `depends_on` starts after
//! the services it names, a one-shot container is a job that runs once, and MongoDB 5.0 and later
//! get `guest.cpu: v3`.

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
        std::env::temp_dir().join(format!("hydo-compose-ds-{}-{tag}", std::process::id())),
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

/// The lines of one service's entry in the written manifest.
fn entry<'a>(m: &'a str, name: &str) -> Vec<&'a str> {
    m.lines()
        .skip_while(|l| *l != format!("  - name: {name}"))
        .skip(1)
        .take_while(|l| !l.starts_with("  - name:") && !l.is_empty())
        .collect()
}

fn key<'a>(m: &'a str, name: &str, k: &str) -> Option<&'a str> {
    let p = format!("    {k}: ");
    entry(m, name)
        .into_iter()
        .find_map(|l| l.strip_prefix(p.as_str()))
}

fn order(m: &str) -> Vec<String> {
    let v = hydo_manifest::yaml::parse_yaml(m, "hydo.yaml").unwrap();
    hydo_manifest::service_order(&v["services"]).unwrap()
}

/// compose.yml, compose.database.yml and compose.nats.yml of RocketChat/rocketchat-compose in
/// one file, as campaign J merged them (without the exporters).
const ROCKETCHAT: &str = r#"services:
  rocketchat:
    image: docker.io/rocketchat/rocket.chat:9.0.1
    restart: always
    environment:
      ROOT_URL: http://localhost
      PORT: 3000
      MONGO_URL: mongodb://mongodb:27017/rocketchat?replicaSet=rs0
      TRANSPORTER: monolith+nats://nats:4222
    expose:
      - 3000
    ports:
      - "0.0.0.0:3000:3000"
  mongodb-fix-permission-container:
    image: docker.io/mongodb/mongodb-community-server:8.2-ubi8
    restart: on-failure
    user: "0"
    volumes:
      - mongodb_data:/data/db:rw
    environment:
      MONGODB_USER_ID: 1001
    entrypoint: |
      sh -xc '
        owner="$$(stat -c %u /data/db)";
        if [ "$$owner" != "$$MONGODB_USER_ID" ]; then
          chown -R "$$MONGODB_USER_ID" /data/db;
        else echo "=====> Nothing to do"; fi;
      '
  mongodb-init-container:
    image: docker.io/mongodb/mongodb-community-server:8.2-ubi8
    restart: on-failure
    user: "0"
    environment:
      MONGODB_REPLICA_SET_NAME: rs0
      MONGODB_URI: mongodb://mongodb:27017/?directConnection=true
      MONGODB_ADVERTISED_HOSTNAME: mongodb
    volumes:
      - mongodb_data:/data/db:rw
    entrypoint: |
      sh -xc '
        until mongosh "$$MONGODB_URI" --eval "db.adminCommand(\"ping\")" >/dev/null 2>&1; do
          sleep 5;
        done;
        mongosh "$$MONGODB_URI" --eval "rs.initiate()";
      '
  mongodb:
    image: docker.io/mongodb/mongodb-community-server:8.2-ubi8
    restart: always
    volumes:
      - mongodb_data:/data/db:rw
    user: "1001"
    entrypoint: [sh, -ec, "exec mongod --replSet rs0 --bind_ip_all"]
    environment:
      MONGODB_ADVERTISED_HOSTNAME: mongodb
    healthcheck:
      test: ["CMD", "mongosh", "mongodb://mongodb:27017/?directConnection=true", "--eval", "db.adminCommand(\"ping\")"]
    ports:
      - "127.0.0.1:27017:27017"
  nats:
    image: docker.io/nats:2.11-alpine
    restart: always
    expose:
      - 4222
    command: --http_port 8222
volumes:
  mongodb_data: {driver: local}
"#;

#[test]
fn rocketchat_starts_as_under_docker() {
    let m = import("rc", ROCKETCHAT);
    // the services that rocketchat's environment names start first, and the job that
    // initiates the replica set runs in its setup, after MongoDB is ready
    assert_eq!(
        key(&m, "rocketchat", "depends_on"),
        Some("[mongodb, nats, mongodb_init_container]"),
        "{m}"
    );
    assert_eq!(
        order(&m),
        [
            "mongodb_fix_permission_container",
            "mongodb",
            "nats",
            "mongodb_init_container",
            "rocketchat"
        ],
        "{m}"
    );
    let setup = key(&m, "rocketchat", "setup").unwrap_or_default();
    assert!(
        setup.contains("[ -f /data/.hydo/job.mongodb_init_container.done ] || { hydo-oci mongodb_init_container sh -xc ")
            && setup.contains(": > /data/.hydo/job.mongodb_init_container.done && sync; }"),
        "{m}"
    );
    // the job that owns the volume for MongoDB runs before MongoDB starts
    assert_eq!(
        key(&m, "mongodb", "depends_on"),
        Some("[mongodb_fix_permission_container]"),
        "{m}"
    );
    assert!(
        key(&m, "mongodb", "setup")
            .unwrap_or_default()
            .contains("hydo-oci mongodb_fix_permission_container sh -xc "),
        "{m}"
    );
    // the job fills the empty volume from its image first; MongoDB's mount must not give the
    // volume the image folder's owner back after the job changed it
    assert!(
        entry(&m, "mongodb").contains(&"      - {src: /data/vol/mongodb_data, dst: /data/db}"),
        "{m}"
    );
    assert!(
        entry(&m, "mongodb_fix_permission_container")
            .contains(&"      - {src: /data/vol/mongodb_data, dst: /data/db, copy_up: true}"),
        "{m}"
    );
    // the one-shot containers are jobs: they idle, have no port check and no restart policy
    for j in ["mongodb_init_container", "mongodb_fix_permission_container"] {
        let e = entry(&m, j);
        assert!(e.iter().any(|l| l.starts_with("    job: true")), "{j}\n{m}");
        assert_eq!(key(&m, j, "ready"), Some("\"true\""), "{j}\n{m}");
        assert_eq!(key(&m, j, "restart"), None, "{j}\n{m}");
        assert!(
            key(&m, j, "entrypoint")
                .unwrap_or_default()
                .contains("sleep"),
            "{j}\n{m}"
        );
    }
    assert_eq!(
        key(&m, "mongodb_init_container", "depends_on"),
        Some("[mongodb]")
    );
    // MongoDB 8.2 needs AVX
    assert!(m.contains("\n  cpu: v3 "), "{m}");
    assert!(
        m.contains("MongoDB 8.2-ubi8 needs AVX (guest.cpu: v3)"),
        "{m}"
    );
    assert!(!m.contains("provision:"), "{m}");
}

#[test]
fn peers_keep_the_compose_order() {
    // nodes of one image name each other in their join lists: no order is read from that
    let m = import(
        "peers",
        "services:\n  a:\n    image: redis:7.2.4\n    command: [node, --join, b:7000]\n  b:\n    image: redis:7.2.4\n    command: [node, --join, a:7000]\n",
    );
    assert_eq!(key(&m, "a", "depends_on"), None, "{m}");
    assert_eq!(key(&m, "b", "depends_on"), None, "{m}");
    assert_eq!(order(&m), ["a", "b"], "{m}");
    // two programs that name each other: the first names the second, so it starts after it,
    // and the edge back would close a cycle
    let m = import(
        "cycle",
        "services:\n  a:\n    image: example/a:1\n    command: [a, --peer, b:7000]\n  b:\n    image: example/b:1\n    command: [b, --peer, a:7000]\n",
    );
    assert_eq!(key(&m, "a", "depends_on"), Some("[b]"), "{m}");
    assert_eq!(key(&m, "b", "depends_on"), None, "{m}");
    assert_eq!(order(&m), ["b", "a"], "{m}");
}

#[test]
fn servers_and_explicit_orders_stay() {
    let m = import(
        "servers",
        "services:\n  db:\n    image: postgres:16\n  api:\n    image: redis:7.2.4\n    depends_on: [db]\n    environment:\n      CACHE: cache:6379\n  cache:\n    image: redis:7.2.4\n  c2:\n    image: redis:7.2.4\n    restart: on-failure\n    command: [agent, --retry-join, db]\n",
    );
    // depends_on in the Compose file stays as it is
    assert_eq!(key(&m, "api", "depends_on"), Some("[db]"), "{m}");
    // a node with restart: on-failure and no port is not a job: its name says nothing of once
    assert!(
        !entry(&m, "c2").iter().any(|l| l.contains("job: true")),
        "{m}"
    );
    assert!(m.contains("# cpu: v3"), "{m}");
}

#[test]
fn a_seed_without_a_place_runs_in_provision() {
    let m = import(
        "seed",
        "services:\n  app:\n    image: redis:7.2.4\n    ports: [\"6379:6379\"]\n  seed:\n    image: redis:7.2.4\n    command: [redis-cli, -h, other, set, k, v]\n",
    );
    assert!(
        entry(&m, "seed").iter().any(|l| l.contains("job: true")),
        "{m}"
    );
    let prov = m.split("\nprovision: ").nth(1).unwrap_or_default();
    assert!(
        prov.lines()
            .take(3)
            .any(|l| l.contains("hydo-oci seed redis-cli -h other set k v")),
        "{m}"
    );
    assert_eq!(key(&m, "app", "setup"), None, "{m}");
}

#[test]
fn old_mongodb_keeps_the_default_cpu() {
    let m = import("mongo4", "services:\n  db:\n    image: mongo:4.4\n");
    assert!(m.contains("# cpu: v3"), "{m}");
    let m = import("mongo7", "services:\n  db:\n    image: mongo:7.0\n");
    assert!(m.contains("\n  cpu: v3 "), "{m}");
    let m = import(
        "mexpress",
        "services:\n  ui:\n    image: mongo-express:1.0\n",
    );
    assert!(m.contains("# cpu: v3"), "{m}");
}

/// Milestone 495 (tentative number): a service that is not root gets its folders on the data
/// disk while they are empty (`owner: user`), as the documentation's `chown 1000` of a bind
/// folder gives before the first `docker compose up` (Vikunja's example Compose file: Docker
/// makes `./files` and `./db` as root, and Vikunja as the user 1000 cannot write there). A root
/// service, a tmpfs and a folder of the read-only root keep their mounts.
#[test]
fn a_service_that_is_not_root_owns_its_data_folders() {
    let y = import(
        "owner",
        "services:
  vikunja:
    image: vikunja/vikunja:2.8.0
    user: \"1000\"
    volumes:
      - ./files:/app/vikunja/files
      - ./db:/db
      - cache:/cache
    tmpfs: /tmp/x
  db:
    image: postgres:17
    volumes:
      - pg:/var/lib/postgresql/data
volumes:
  cache:
  pg:
",
    );
    let v = entry(&y, "vikunja").join("\n");
    for want in [
        "      - {src: /data/vol/bind-files, dst: /app/vikunja/files, owner: user}",
        "      - {src: /data/vol/bind-db, dst: /db, owner: user}",
        "      - {src: /data/vol/cache, dst: /cache, copy_up: true, owner: user}",
        "      - {src: /etc/hosts, dst: /etc/hosts}\n",
    ] {
        assert!(v.contains(want), "{want}\n{v}");
    }
    assert!(
        !v.lines()
            .any(|l| l.contains("tmpfs: true") && l.contains("owner")),
        "{v}"
    );
    assert!(y.contains("owner: user: its folders on the data disk (/app/vikunja/files, /db, /cache) belong to the user 1000 while they are empty"), "{y}");
    let d = entry(&y, "db").join("\n");
    assert!(!d.contains("owner"), "{d}");
    // the written file is a valid project
    hydo_manifest::from_embedded(&y, None).unwrap_or_else(|e| panic!("{e}\n{y}"));
}
