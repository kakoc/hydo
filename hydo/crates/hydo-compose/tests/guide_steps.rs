//! Milestone 437 (tentative number): what a project's guide has a person do before
//! `docker compose up`, which `hydo onboard --auto` stopped on (open item 239): copy
//! `.env.example`, generate a secret, choose Uptime Kuma's database, give PostgreSQL a
//! password, run Chatwoot's one-time `db:chatwoot_prepare`. Also a service that only holds
//! settings for others (Chatwoot's `base`), and the readiness of a first start's migrations.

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

/// The written manifest of a Compose file with other files beside it.
fn import(tag: &str, compose: &str, beside: &[(&str, &str)]) -> String {
    let d = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-compose-gs-{}-{tag}", std::process::id())),
    );
    std::fs::write(d.join("docker-compose.yml"), compose).unwrap();
    for (n, t) in beside {
        std::fs::write(d.join(n), t).unwrap();
    }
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
fn entry(m: &str, name: &str) -> String {
    m.lines()
        .skip_while(|l| *l != format!("  - name: {name}"))
        .skip(1)
        .take_while(|l| !l.starts_with("  - name:") && !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Chatwoot's docker-compose.production.yaml (4.20.3), shortened.
const CHATWOOT: &str = r#"version: '3'

services:
  base: &base
    image: chatwoot/chatwoot:latest
    env_file: .env ## Change this file for customized env variables
    volumes:
      - storage_data:/app/storage

  rails:
    <<: *base
    depends_on:
      - postgres
      - redis
    ports:
      - '127.0.0.1:3000:3000'
    environment:
      - RAILS_ENV=production
    entrypoint: docker/entrypoints/rails.sh
    command: ['bundle', 'exec', 'rails', 's', '-p', '3000', '-b', '0.0.0.0']
    restart: always

  sidekiq:
    <<: *base
    depends_on:
      - postgres
      - redis
    command: ['bundle', 'exec', 'sidekiq', '-C', 'config/sidekiq.yml']
    restart: always

  postgres:
    image: pgvector/pgvector:pg16
    restart: always
    environment:
      - POSTGRES_DB=chatwoot
      - POSTGRES_USER=postgres
      # Please provide your own password.
      - POSTGRES_PASSWORD=

  redis:
    image: redis:alpine
    restart: always
    command: ["sh", "-c", "redis-server --requirepass \"$REDIS_PASSWORD\""]
    env_file: .env

volumes:
  storage_data:
"#;

#[test]
fn chatwoots_guide_steps() {
    let m = import(
        "chatwoot",
        CHATWOOT,
        &[(
            ".env.example",
            "SECRET_KEY_BASE=replace_with_lengthy_secure_hex\nPOSTGRES_HOST=postgres\nREDIS_PASSWORD=\n",
        )],
    );
    // `base` only holds what rails and sidekiq merge
    assert!(!m.contains("  - name: base\n"), "{m}");
    assert!(
        m.contains("service base only holds the settings that rails and sidekiq merge"),
        "{m}"
    );
    // the env_file's values come from the example beside it
    let rails = entry(&m, "rails");
    // Milestone 479 (tentative number): the example's placeholder secret became a test
    // secret, in hexadecimal digits as the placeholder says
    let hex = hydo_compose::interp::secret_of_form(
        "SECRET_KEY_BASE",
        hydo_compose::interp::SecretForm::Hex(64),
    );
    assert!(
        rails.contains(&format!("      SECRET_KEY_BASE: \"{hex}\"")),
        "{rails}"
    );
    assert!(
        m.contains("SECRET_KEY_BASE is the placeholder \"replace_with_lengthy_secure_hex\""),
        "{m}"
    );
    assert!(
        m.contains("env_file .env does not exist: its values come from .env.example"),
        "{m}"
    );
    // the guide's one-time prepare, once for the data disk
    assert!(
        rails.contains("[ -f /data/.hydo/first.rails.done ] || { hydo-oci rails bundle exec rails db:chatwoot_prepare && mkdir -p /data/.hydo && : > /data/.hydo/first.rails.done && sync; }"),
        "{rails}"
    );
    assert!(!entry(&m, "sidekiq").contains("db:chatwoot_prepare"));
    // a first start's migrations may outlive the readiness limit while the output grows
    assert!(rails.contains("    ready_while_output: 600"), "{rails}");
    assert!(!entry(&m, "postgres").contains("ready_while_output"));
    // PostgreSQL without a password
    assert!(
        entry(&m, "postgres").contains("      POSTGRES_HOST_AUTH_METHOD: \"trust\""),
        "{m}"
    );
}

#[test]
fn twentys_and_uptime_kumas_guide_steps() {
    let m = import(
        "twenty",
        "services:\n  server:\n    image: twentycrm/twenty:latest\n    environment:\n      SERVER_URL: ${SERVER_URL}\n      ENCRYPTION_KEY: ${ENCRYPTION_KEY}\n      FALLBACK_ENCRYPTION_KEY: ${FALLBACK_ENCRYPTION_KEY}\n  kuma:\n    image: louislam/uptime-kuma:2\n    ports:\n      - \"3001:3001\"\n",
        &[(
            ".env.example",
            "SERVER_URL=http://localhost:3000\n# ENCRYPTION_KEY=replace_me_with_a_random_string\n",
        )],
    );
    let server = entry(&m, "server");
    assert!(
        server.contains("      SERVER_URL: \"http://localhost:3000\""),
        "{server}"
    );
    assert!(
        server.contains(
            "      ENCRYPTION_KEY: \"hydo-test-secret-encryption-key-0123456789abcdef0123456789abcdef\""
        ),
        "{server}"
    );
    assert!(
        server.contains("      FALLBACK_ENCRYPTION_KEY: \"\""),
        "{server}"
    );
    assert!(
        entry(&m, "kuma").contains("      UPTIME_KUMA_DB_TYPE: \"sqlite\""),
        "{m}"
    );
}

/// Milestone 445 (tentative number): what campaigns L and M met in the import. Windmill's
/// indexer has `deploy.replicas: 0`, which Docker does not start; Firefly III's cron installs a
/// package at each start (a warning names it); a service that runs as a user other than root
/// gets its output file writable for that user in `setup:` (php-fpm as www-data opens
/// `/proc/self/fd/2`), before its own setup.
#[test]
fn campaign_l_and_m_import_steps() {
    let m = import(
        "lm",
        r#"services:
  db:
    image: postgres:18
    environment:
      POSTGRES_PASSWORD: changeme
  windmill_server:
    image: ghcr.io/windmill-labs/windmill:main
    expose: [8000]
    depends_on: [db]
  windmill_indexer:
    image: ghcr.io/windmill-labs/windmill:main
    deploy:
      replicas: 0 # set to 1 to enable full-text job and log search
    depends_on: [db]
  cron:
    image: alpine
    command: ["sh", "-c", "apk add tzdata && (ln -s /usr/share/zoneinfo/$$TZ /etc/localtime || true) && exec crond -f"]
  app:
    image: fireflyiii/core:latest
    user: www-data
    ports: ["80:8080"]
  web:
    image: nginx:alpine
    user: "101"
    command: ["sh", "-c", "apt-get update && apt-get install -y --no-install-recommends curl ca-certificates; nginx -g 'daemon off;'"]
"#,
        &[],
    );
    assert!(!m.contains("  - name: windmill_indexer\n"), "{m}");
    assert!(
        m.contains("service windmill_indexer has deploy.replicas 0, so `docker compose up` starts none of it; it was left out"),
        "{m}"
    );
    assert!(m.contains("  - name: windmill_server\n"), "{m}");
    assert!(
        m.contains("cron: its command installs tzdata with `apk add` at each start, which needs a package mirror"),
        "{m}"
    );
    assert!(
        m.contains("web: its command installs curl and ca-certificates with `apt-get install` at each start"),
        "{m}"
    );
    let app = entry(&m, "app");
    assert!(
        app.contains("    setup: \"touch \\\"$HYDO_LOG\\\" && chmod 0666 \\\"$HYDO_LOG\\\"\""),
        "{app}"
    );
    assert!(entry(&m, "web").contains("chmod 0666"), "{m}");
    assert!(!entry(&m, "db").contains("chmod 0666"), "{m}");
    assert!(!entry(&m, "cron").contains("chmod 0666"), "{m}");
}

/// Milestone 479 (tentative number): campaign R's Compose files. Docmost's placeholder
/// `APP_SECRET`, which its server refuses, and Umami's required `APP_SECRET` without a `.env`
/// and its placeholder two-factor key, each a test secret in the form that the file's comment
/// names; a password placeholder stays (the database's URL holds the same value). A file
/// without variables reads no example `.env` and warns of none.
#[test]
fn campaign_r_placeholder_secrets() {
    let m = import(
        "docmost",
        r#"services:
  docmost:
    image: docmost/docmost:latest
    environment:
      APP_URL: 'http://localhost:3000'
      APP_SECRET: 'REPLACE_WITH_LONG_SECRET'
      DATABASE_URL: 'postgresql://docmost:STRONG_DB_PASSWORD@db:5432/docmost'
  db:
    image: postgres:18
    environment:
      POSTGRES_PASSWORD: STRONG_DB_PASSWORD
"#,
        &[(".env.example", "APP_SECRET=\n")],
    );
    let d = entry(&m, "docmost");
    let t = hydo_compose::interp::test_secret("APP_SECRET");
    assert!(d.contains(&format!("      APP_SECRET: \"{t}\"")), "{d}");
    assert!(d.contains("STRONG_DB_PASSWORD@db"), "a password stays: {d}");
    assert!(entry(&m, "db").contains("      POSTGRES_PASSWORD: \"STRONG_DB_PASSWORD\""));
    assert!(!m.contains("no .env beside the Compose file"), "{m}");
    let u = import(
        "umami",
        r#"services:
  umami:
    image: ghcr.io/umami-software/umami:latest
    environment:
      DATABASE_URL: postgresql://umami:umami@db:5432/umami
      # Generate with: openssl rand -hex 32
      APP_SECRET: ${APP_SECRET:?Set APP_SECRET in your .env file}
      # Required for two-factor authentication, generate with: openssl rand -hex 32
      TWO_FACTOR_ENCRYPTION_KEY: replace-me-with-a-64-character-hex-string
"#,
        &[],
    );
    let e = entry(&u, "umami");
    for k in ["APP_SECRET", "TWO_FACTOR_ENCRYPTION_KEY"] {
        let v = hydo_compose::interp::secret_of_form(k, hydo_compose::interp::SecretForm::Hex(64));
        assert!(e.contains(&format!("      {k}: \"{v}\"")), "{k}: {e}");
    }
    assert!(
        u.contains("${APP_SECRET} is required and not set (Set APP_SECRET in your .env file); it became the test secret"),
        "{u}"
    );
}

/// Milestone 499 (tentative number): what the guides of three apps that hydo had not seen have a
/// person write before the first start. Wakapi's Compose secrets come from environment variables
/// that nobody set: each becomes a file in the root with a test secret, shared by both services.
/// Snipe-IT's guide copies `.env.docker` (not its `.env.example`) to `.env`, whose `APP_KEY` is
/// empty under "REQUIRED. Generate an APP_KEY with ... artisan key:generate": it gets Laravel's
/// form. A MariaDB without a root password gets MYSQL_ALLOW_EMPTY_PASSWORD. Joplin Server's
/// every service is in a profile: the smallest profile is taken.
#[test]
fn milestone_499_what_a_guide_has_a_person_write() {
    let w = import(
        "secrets-env",
        r#"services:
  app:
    image: ghcr.io/example/app:1
    environment:
      DB_PASSWORD_FILE: /run/secrets/db_password
    secrets:
      - source: db_password
        target: db_password
        uid: '1000'
        mode: '0400'
  db:
    image: postgres:17
    environment:
      POSTGRES_PASSWORD_FILE: /run/secrets/db_password
    secrets:
      - db_password
secrets:
  db_password:
    environment: APP_DB_PASSWORD
"#,
        &[],
    );
    let t = hydo_compose::interp::test_secret("APP_DB_PASSWORD");
    assert!(
        w.contains(&format!(
            "    /etc/hydo/compose/secret/db_password: \"{t}\""
        )),
        "{w}"
    );
    for s in ["app", "db"] {
        assert!(
            entry(&w, s).contains(
                "      - {src: /etc/hydo/compose/secret/db_password, dst: /run/secrets/db_password}"
            ),
            "{s}: {w}"
        );
    }
    assert!(
        !entry(&w, "db").contains("POSTGRES_HOST_AUTH_METHOD"),
        "the password file is the password: {w}"
    );
    let s = import(
        "envdocker",
        r#"services:
  app:
    image: snipe/snipe-it:latest
    env_file:
      - .env
  db:
    image: mariadb:13.0.2
    environment:
      MYSQL_DATABASE: ${DB_DATABASE}
      MYSQL_ROOT_PASSWORD: ${MYSQL_ROOT_PASSWORD}
"#,
        &[
            (".env.example", "APP_KEY=ChangeMe\nDB_DATABASE=null\n"),
            (
                ".env.docker",
                "# REQUIRED. Generate an APP_KEY with `docker compose run --rm app php artisan key:generate --show` and paste the output here.\nAPP_KEY=\nDB_DATABASE=snipeit\n",
            ),
        ],
    );
    let a = entry(&s, "app");
    let k =
        hydo_compose::interp::secret_of_form("APP_KEY", hydo_compose::interp::SecretForm::Laravel);
    assert!(k.starts_with("base64:") && k.len() == 51, "{k}");
    assert!(a.contains(&format!("      APP_KEY: \"{k}\"")), "{a}");
    let d = entry(&s, "db");
    assert!(d.contains("      MYSQL_DATABASE: \"snipeit\""), "{d}");
    assert!(
        d.contains("      MYSQL_ALLOW_EMPTY_PASSWORD: \"yes\""),
        "{d}"
    );
    let j = import(
        "profiles",
        r#"services:
  db:
    image: postgres:16
    profiles: [full, server]
  app:
    image: joplin/server:latest
    profiles: [full, server]
  transcribe:
    image: joplin/transcribe:latest
    profiles: [full]
"#,
        &[],
    );
    assert!(
        j.contains("  - name: app") && j.contains("  - name: db"),
        "{j}"
    );
    assert!(!j.contains("  - name: transcribe"), "{j}");
    assert!(j.contains("the import takes the profile server"), "{j}");
    // Ghostfolio's example env file builds its database URL from its own lines above, and
    // Joplin Server's example is `.env-sample`
    let g = import(
        "envfile-interp",
        r#"services:
  app:
    image: ghostfolio/ghostfolio:latest
    env_file:
      - .env
"#,
        &[(
            ".env-sample",
            "POSTGRES_USER=user\nPOSTGRES_PASSWORD=pw\nDATABASE_URL=postgresql://${POSTGRES_USER}:${POSTGRES_PASSWORD}@postgres:5432/db\n",
        )],
    );
    assert!(
        entry(&g, "app").contains("      DATABASE_URL: \"postgresql://user:pw@postgres:5432/db\""),
        "{g}"
    );
    // a service that names its secrets by `*_FILE` variables gets a BUGGIFY file that is
    // always there; a database image does not
    assert!(
        entry(&w, "app").contains("      HYDO_BUGGIFY_FILE: \"/dev/null\""),
        "{w}"
    );
    assert!(!entry(&w, "db").contains("HYDO_BUGGIFY_FILE"), "{w}");
}

/// Milestone 503 (tentative number): the first administrator that a Compose file leaves in
/// comments gets hydo's test account (its user's variables of the same prefix too, not a
/// variable that names a file, not a database's password), and a service's missing env file in a
/// subfolder takes the example of the same name in the Compose file's folder.
#[test]
fn milestone_503_a_commented_administrator_and_an_example_elsewhere() {
    let w = import(
        "commented-admin",
        r#"services:
  app:
    image: ghcr.io/example/board:2
    environment:
      - BASE_URL=http://localhost:3000
      # - DB_ADMIN_PASSWORD=dbpw
      # Do not comment out DEFAULT_ADMIN_EMAIL if you want to keep this user
      # - DEFAULT_ADMIN_EMAIL=demo@demo.demo
      # - DEFAULT_ADMIN_PASSWORD=demo
      # - DEFAULT_ADMIN_PASSWORD__FILE=/run/secrets/default_admin_password
      # - DEFAULT_ADMIN_NAME=Demo Demo
      # - DEFAULT_ADMIN_USERNAME=demo
  db:
    image: postgres:16
    environment:
      # ADMIN_PASSWORD: not-this-service
      POSTGRES_PASSWORD: pw
"#,
        &[],
    );
    let a = entry(&w, "app");
    for want in [
        "      DEFAULT_ADMIN_PASSWORD: \"Hydo-drive-pass-1\"",
        "      DEFAULT_ADMIN_EMAIL: \"hydo-drive@example.com\"",
        "      DEFAULT_ADMIN_USERNAME: \"hydodrive\"",
        "      DEFAULT_ADMIN_NAME: \"hydodrive\"",
    ] {
        assert!(a.contains(want), "{want}: {a}");
    }
    assert!(!a.contains("__FILE") && !a.contains("DB_ADMIN"), "{a}");
    assert!(!entry(&w, "db").contains("ADMIN_PASSWORD"), "{w}");
    let d = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-compose-gs-{}-elsewhere", std::process::id())),
    );
    std::fs::create_dir_all(d.join("apps/web")).unwrap();
    std::fs::create_dir_all(d.join(".git")).unwrap();
    std::fs::write(
        d.join("docker-compose.yml"),
        "services:\n  web:\n    image: ghcr.io/example/web:1\n    env_file:\n      - path: apps/web/.env\n        required: false\n",
    )
    .unwrap();
    std::fs::write(d.join(".env.example"), "SITE_NAME=example\n").unwrap();
    let a = vec![
        d.join("docker-compose.yml").display().to_string(),
        "--no-resolve".into(),
    ];
    assert_eq!(
        hydo_compose::main_with_clock(&a, &mut Refuses, Some(1794096000)),
        0
    );
    let m = std::fs::read_to_string(d.join("hydo.yaml")).unwrap();
    assert!(
        entry(&m, "web").contains("      SITE_NAME: \"example\""),
        "{m}"
    );
}

/// The written manifest of a Compose file of the name `file` with other files beside it.
fn import_named(tag: &str, file: &str, compose: &str, beside: &[(&str, &str)]) -> String {
    let d = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-compose-gs-{}-{tag}", std::process::id())),
    );
    std::fs::write(d.join(file), compose).unwrap();
    for (n, t) in beside {
        std::fs::write(d.join(n), t).unwrap();
    }
    let a = vec![d.join(file).display().to_string(), "--no-resolve".into()];
    assert_eq!(
        hydo_compose::main_with_clock(&a, &mut Refuses, Some(1794096000)),
        0
    );
    std::fs::read_to_string(d.join("hydo.yaml")).unwrap()
}

/// Milestone 505 (tentative number): a missing `.env` whose example's name goes on with the
/// words of the Compose file's name (`.env.docker.production` for
/// `docker-compose.production.yml`, not the local or SQLite setups' examples). Its placeholder
/// of the application's own secret gets one test secret under the variable's name, which every
/// service and the bound file see; the bind `./.env:/app/.env` is the example's text as a file on
/// the data disk, which the service's setup puts there once.
#[test]
fn milestone_505_an_example_by_the_compose_files_name_and_a_bound_env_file() {
    let w = import_named(
        "bound-env",
        "docker-compose.production.yml",
        r#"services:
  app:
    image: docker.io/example/links:2
    volumes:
      - ./.env:/app/.env
  db:
    image: docker.io/library/mariadb:12.0
    environment:
      - MYSQL_ROOT_PASSWORD=${DB_PASSWORD}
      - MYSQL_PASSWORD=${DB_PASSWORD}
  search:
    image: docker.io/getmeili/meilisearch:v1.16
    environment:
      - MEILI_MASTER_KEY=${MEILISEARCH_KEY}
"#,
        &[
            (
                ".env.docker.production",
                "# for Docker\nDB_PASSWORD=pw-docker\nMEILISEARCH_KEY=ChangeThisToASecurePassword!\n",
            ),
            (".env.local.production", "DB_PASSWORD=pw-local\n"),
            (".env.sqlite.production", "DB_PASSWORD=pw-sqlite\n"),
        ],
    );
    assert!(
        entry(&w, "db").contains("      MYSQL_PASSWORD: \"pw-docker\""),
        "{w}"
    );
    let secret = "hydo-test-secret-meilisearch-key-0123456789abcdef0123456789abcdef";
    assert!(
        entry(&w, "search").contains(&format!("      MEILI_MASTER_KEY: \"{secret}\"")),
        "{w}"
    );
    let a = entry(&w, "app");
    assert!(
        a.contains("      - {src: /data/vol/bind-env/.env, dst: /app/.env}"),
        "{a}"
    );
    assert!(
        a.contains("    setup: \"[ -e /data/vol/bind-env/.env ] || { cp /etc/hydo/compose/bind/0-.env /data/vol/bind-env/.env && chmod 0666 /data/vol/bind-env/.env; }\""),
        "{a}"
    );
    assert!(w.contains("    /etc/hydo/compose/bind/0-.env: |"), "{w}");
    assert!(
        w.contains(&format!("      MEILISEARCH_KEY={secret}\n")),
        "{w}"
    );
    assert!(w.contains("      DB_PASSWORD=pw-docker\n"), "{w}");
}

/// Milestone 505 (tentative number): a `.env` without an example, whose guide has a person
/// write it line by line (`echo "KEY=$(openssl rand ...)" > .env`): those variables, with test
/// values, for the Compose file's interpolation and for each `env_file: .env`.
#[test]
fn milestone_505_a_dot_env_that_the_guide_writes() {
    let w = import(
        "docs-env",
        r#"services:
  db:
    image: postgres:16
    env_file:
      - .env
    environment:
      POSTGRES_PASSWORD: ${POSTGRESQL_PASSWORD:?POSTGRESQL_PASSWORD is required}
  web:
    image: ghcr.io/example/files:4
    env_file:
      - .env
    environment:
      - DATABASE_URL=postgres://files:${POSTGRESQL_PASSWORD}@db:5432/files
"#,
        &[(
            "README.md",
            "## Install\n\n```bash\necho \"POSTGRESQL_PASSWORD=$(openssl rand -base64 42 | tr -dc A-Za-z0-9 | cut -c -32 | tr -d '\\n')\" > .env\necho \"CORE_SECRET=$(openssl rand -base64 42 | tr -dc A-Za-z0-9 | cut -c -32 | tr -d '\\n')\" >> .env\n```\n",
        )],
    );
    let db = entry(&w, "db");
    assert!(
        db.contains("      POSTGRES_PASSWORD: \"hydo-test-password\""),
        "{db}"
    );
    let web = entry(&w, "web");
    assert!(
        web.contains("      DATABASE_URL: \"postgres://files:hydo-test-password@db:5432/files\""),
        "{web}"
    );
    assert!(web.contains("      CORE_SECRET: \""), "{web}");
}

/// Milestone 535 (tentative number): Compose interpolates the values of `.env` from the lines
/// above. Novu's `.env.example` builds `MONGO_URL` from `MONGO_INITDB_ROOT_USERNAME` and
/// `MONGO_INITDB_ROOT_PASSWORD`, and `API_ROOT_URL` from `HOST_NAME`; before, its services got the
/// text `${MONGO_INITDB_ROOT_USERNAME}`. A value in single quotes stays as written, `$$` and `\$`
/// in double quotes are a `$`, and a line below is not seen. A service's env file keeps a value in
/// single quotes as written too.
#[test]
fn milestone_535_dot_env_values_use_the_lines_above() {
    let m = import(
        "dotenv-interp",
        r#"services:
  api:
    image: ghcr.io/example/api:3
    environment:
      MONGO_URL: ${MONGO_URL}
      API_ROOT_URL: ${API_ROOT_URL}
      PORT_DEFAULT: ${PORT_DEFAULT}
      LATER: ${LATER}
      LITERAL: ${LITERAL}
      QUOTED: ${QUOTED}
      ESCAPED: ${ESCAPED}
      DQ_ESC: ${DQ_ESC}
  worker:
    image: ghcr.io/example/worker:3
    env_file: worker.env
"#,
        &[
            (
                ".env",
                "MONGO_INITDB_ROOT_USERNAME=root\nMONGO_INITDB_ROOT_PASSWORD=secret\nMONGO_URL=mongodb://${MONGO_INITDB_ROOT_USERNAME}:${MONGO_INITDB_ROOT_PASSWORD}@mongodb:27017/novu-db?authSource=admin\nHOST_NAME=http://localhost\nAPI_ROOT_URL=${HOST_NAME}:3000\nPORT_DEFAULT=${API_PORT:-3000}\nLATER=${DEFINED_BELOW}\nDEFINED_BELOW=x\nLITERAL='${HOST_NAME}'\nQUOTED=\"${HOST_NAME}/q\"\nESCAPED=a$$b\nDQ_ESC=\"cost \\$5\"\n",
            ),
            (
                "worker.env",
                "W_LITERAL='a$HOST_NAME'\nW_MIXED=$$x-${HOST_NAME}\n",
            ),
        ],
    );
    let api = entry(&m, "api");
    for want in [
        "      MONGO_URL: \"mongodb://root:secret@mongodb:27017/novu-db?authSource=admin\"",
        "      API_ROOT_URL: \"http://localhost:3000\"",
        "      PORT_DEFAULT: \"3000\"",
        "      LATER: \"\"",
        "      LITERAL: \"${HOST_NAME}\"",
        "      QUOTED: \"http://localhost/q\"",
        "      ESCAPED: \"a$b\"",
        "      DQ_ESC: \"cost $5\"",
    ] {
        assert!(api.contains(want), "{want}\n{api}");
    }
    let worker = entry(&m, "worker");
    for want in [
        "      W_LITERAL: \"a$HOST_NAME\"",
        "      W_MIXED: \"$x-http://localhost\"",
    ] {
        assert!(worker.contains(want), "{want}\n{worker}");
    }
}
