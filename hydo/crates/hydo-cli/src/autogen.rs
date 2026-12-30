//! The generator of `hydo onboard --auto` (docs/design/auto-onboard.md): from the `hydo.yaml`
//! that `hydo compose` wrote and the repository's own files, it writes the plan of the ready-made
//! client `hydo-drive` (`workload/helper_drive.conf`), the commands and checks that call it, and
//! the manifest's workload, `test:`, `checks:` and `errors:` in place of the import's TODO
//! placeholders.
//!
//! A service gets a resource of the plan, in this order of sources:
//! 1. its image: a Redis-compatible store (Redis, Valkey, KeyDB, Dragonfly, Garnet, Redict) or a
//!    known HTTP API (Meilisearch). A store whose command line syncs each write (`appendfsync
//!    always`, `--aof-commit-wait`) acknowledges with the write's answer, any other with the
//!    answer of `SAVE`; a replica (`--replicaof`, `--slaveof`) is checked against its primary;
//! 2. the repository's OpenAPI description (`openapi.*`, `swagger.*`, in 3.0 or 3.1): a
//!    collection with a create and a read by id;
//! 3. `hydo rules scan --kind writes`: a POST route of class `data`, with a read guessed at
//!    `<path>/{id}` and a body guessed from common field names (`guess`, so the trial write of
//!    `hydo-drive init` says plainly when the guess is wrong).
//!
//! Beside those, since Milestone 427 (tentative number):
//! - a SQL database (PostgreSQL, MySQL, MariaDB, Percona) gets hydo-sql's `set` and `bank`
//!   workloads through `hydo sql-gen`'s files, with the credentials of the image's environment;
//! - NATS with JetStream, an S3-compatible store (MinIO) and Kafka (or Redpanda) get a resource
//!   of their own driver;
//! - the web apps that the campaigns onboarded most (Directus, Paperless-ngx, Immich, n8n,
//!   Mattermost) get their API with its sign-in: the admin of the image's environment or one
//!   that `init` creates, a session token, and uploads read back byte for byte.
//!
//! A service of none of them gets no resource, and the generator names it.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// One service of the imported manifest.
#[derive(Debug, Clone, Default)]
pub struct Svc {
    pub name: String,
    pub image: String,
    pub cmd: Vec<String>,
    pub env: Vec<(String, String)>,
    pub addr: Option<String>,
    pub port: Option<u16>,
    /// `job: true`: a one-shot job (a migration), which serves no API while the test runs
    /// (Milestone 523, tentative number).
    pub job: bool,
}

/// What the generator wrote.
#[derive(Debug, Default)]
pub struct Generated {
    /// `workload/helper_drive.conf`.
    pub plan: String,
    /// Other files under hydo/: (path, text).
    pub files: Vec<(String, String)>,
    /// The new hydo.yaml.
    pub manifest: String,
    /// One line per service: which resource it got and why, or why none.
    pub said: Vec<String>,
    /// Set when no service got a resource: the one line that says what a person must add. The
    /// plan then holds a commented example, and the rest is written as for a full plan.
    pub needs: Option<String>,
}

/// The access token of the user that `workload/first_drive_0_mastodon` makes (Milestone 432,
/// tentative number).
const MASTODON_TOKEN: &str = "hydo-drive-0123456789abcdef";

/// `workload/first_drive_0_mastodon` for the web service `{svc}`: a confirmed user `hydo_drive`
/// with the plan's token, made once with `rails runner` in the service's image as its user, as
/// the Mastodon example's seed script does (the guest has no DNS for the e-mail's domain).
fn mastodon_signup(svc: &str, domain: &str) -> String {
    format!(
        "#!/bin/sh\n# hydo: timeout=600\n# Mastodon's API needs an access token, which only the sign-in flow of an app or a Rails console\n# makes: a confirmed user hydo_drive with the plan's token, made once in the image of {svc}\n# (`hydo onboard --auto`, Milestone 432).\nexec hydo-oci {svc} /.hydo/busybox chpst -u mastodon bundle exec rails runner '\nUser.define_singleton_method(:skip_mx_check?) {{ true }}\napp = Doorkeeper::Application.find_or_create_by!(name: \"hydo-drive\") do |a|\n  a.redirect_uri = \"urn:ietf:wg:oauth:2.0:oob\"\n  a.scopes = \"read write follow\"\nend\naccount = Account.find_local(\"hydo_drive\")\nif account.nil?\n  user = User.new(email: \"hydo_drive@{domain}\", password: \"hydo-drive-password-1\", agreement: true,\n                  confirmed_at: Time.now.utc, bypass_registration_checks: true)\n  user.account = Account.new(username: \"hydo_drive\")\n  user.save!\n  user.approve! unless user.approved?\n  account = user.account\nend\nunless Doorkeeper::AccessToken.exists?(token: \"{MASTODON_TOKEN}\")\n  t = Doorkeeper::AccessToken.create!(application: app, resource_owner_id: account.user.id, scopes: \"read write follow\")\n  t.update_column(:token, \"{MASTODON_TOKEN}\")\nend\nputs \"hydo-drive: the user hydo_drive signs in with the plan token\"\n'\n"
    )
}

/// Milestone 434: what Rocket.Chat needs in its environment before hydo-drive can sign in and
/// write, added when the service lacks the key: the first admin of an unattended setup, the
/// setup wizard marked done, no request limits (the workload sends more than a person), no
/// sign-in code by e-mail (the guest has no mail server), and lists of up to 1000 messages.
pub const ROCKETCHAT_ENV: &[(&str, &str)] = &[
    ("ADMIN_USERNAME", "hydodrive"),
    ("ADMIN_PASS", "hydo-drive-pass-1"),
    ("ADMIN_EMAIL", "hydo-drive@rocketchat.test"),
    ("OVERWRITE_SETTING_Show_Setup_Wizard", "completed"),
    ("OVERWRITE_SETTING_API_Enable_Rate_Limiter", "false"),
    (
        "OVERWRITE_SETTING_Accounts_TwoFactorAuthentication_Enabled",
        "false",
    ),
    ("OVERWRITE_SETTING_API_Upper_Count_Limit", "1000"),
];

/// Milestone 445 (tentative number): Listmonk's administrator, which it creates at its first
/// start when both are set; its Compose file leaves them empty for a person to fill in or to
/// make the user on the first visit of the web page.
pub const LISTMONK_ENV: &[(&str, &str)] = &[
    ("LISTMONK_ADMIN_USER", "hydodrive"),
    ("LISTMONK_ADMIN_PASSWORD", "hydo-drive-pass-1"),
];

/// Milestone 445 (tentative number): ntfy answers `429` after 60 requests at once from one
/// address, and hydo-drive's commands are one visitor: the guest's addresses are exempt.
pub const NTFY_ENV: &[(&str, &str)] = &[(
    "NTFY_VISITOR_REQUEST_LIMIT_EXEMPT_HOSTS",
    "10.0.0.0/8,127.0.0.0/8",
)];

/// The API token of the Linkding user that `workload/first_drive_0_linkding` makes (Milestone
/// 445, tentative number).
const LINKDING_TOKEN: &str = "hydodrive0123456789abcdef0123456789abcde";

/// `workload/first_drive_0_linkding` for the service `{svc}`: the superuser `hydo-drive` and
/// its API token with the plan's key, made once with Django's shell in the service's image.
fn linkding_token(svc: &str) -> String {
    format!(
        "#!/bin/sh\n# hydo: timeout=300\n# Linkding's REST API takes only an API token, which its settings page or Django's shell\n# makes: the superuser hydo-drive with the plan's token, made once in the image of {svc}\n# (`hydo onboard --auto`, Milestone 445).\nexec hydo-oci {svc} python manage.py shell -c '\nfrom django.contrib.auth.models import User\nfrom bookmarks.models import ApiToken\nu = User.objects.filter(username=\"hydo-drive\").first()\nif u is None:\n    u = User.objects.create_superuser(\"hydo-drive\", \"hydo-drive@example.com\", \"hydo-drive-pass-1\")\nif not ApiToken.objects.filter(key=\"{LINKDING_TOKEN}\").exists():\n    ApiToken.objects.create(user=u, name=\"hydo-drive\", key=\"{LINKDING_TOKEN}\")\nprint(\"hydo-drive: the user hydo-drive signs in with the plan token\")\n'\n"
    )
}

/// Milestone 445 (tentative number): the plan's header of an image's documented default
/// sign-in: Grafana's administrator (`GF_SECURITY_ADMIN_USER` and `GF_SECURITY_ADMIN_PASSWORD`,
/// `admin` and `admin` by default) by basic authentication.
fn default_signin(s: &Svc) -> Option<String> {
    if image_name(&s.image) != "grafana" {
        return None;
    }
    let u = env_of(s, &["GF_SECURITY_ADMIN_USER"]).unwrap_or("admin");
    let p = env_of(s, &["GF_SECURITY_ADMIN_PASSWORD"]).unwrap_or("admin");
    let basic = crate::htmlreport::base64(format!("{u}:{p}").as_bytes());
    Some(format!("  header Authorization: Basic {basic}"))
}

/// A value as a URL-encoded form writes it.
fn form_value(v: &str) -> String {
    v.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Add `env:` lines to the service `svc` of a manifest's text for each key it does not have
/// (Milestone 434), each with the comment `why`. None when the service or its `env:` is not
/// there. Returns the text and the keys added.
pub fn add_env(
    text: &str,
    svc: &str,
    pairs: &[(&str, &str)],
    why: &str,
) -> Option<(String, Vec<String>)> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len() - 1;
    let end = text[start + 1..]
        .find("\n  - name: ")
        .map(|i| start + 1 + i)
        .unwrap_or(text.len());
    let at = start + text[start..end].find("\n    env:\n")? + "\n    env:\n".len();
    let mut lines = String::new();
    let mut added = Vec::new();
    // Milestone 445 (tentative number): a key whose value is empty (`${VAR:-}` of a Compose
    // file, left for a person to fill in) gets the value too
    let mut empty: Vec<(String, String)> = Vec::new();
    for (k, v) in pairs {
        let blank = [
            format!("\n      {k}: \"\"\n"),
            format!("\n      {k}: ''\n"),
            format!("\n      {k}:\n"),
        ];
        if let Some(b) = blank.iter().find(|b| text[start..end].contains(b.as_str())) {
            empty.push((b.clone(), format!("\n      {k}: \"{v}\"   # {why}\n")));
            added.push(k.to_string());
            continue;
        }
        if text[start..end].contains(&format!("\n      {k}: ")) {
            continue;
        }
        lines.push_str(&format!("      {k}: \"{v}\"   # {why}\n"));
        added.push(k.to_string());
    }
    let mut out = text.to_string();
    out.insert_str(at, &lines);
    let shift = lines.len();
    for (b, line) in empty {
        if let Some(i) = out[start..end + shift].find(&b) {
            out.replace_range(start + i..start + i + b.len(), &line);
        }
    }
    Some((out, added))
}

/// The line of `--auto` when the plan names no resource.
pub const NEEDS_RESOURCE: &str = "no service has an API that hydo-drive can write to by itself (no Redis-compatible store, no SQL database, no NATS, S3 or Kafka, no known web app, no OpenAPI description and no write route that the scan reads). Add a `resource` with its `write` and `read` lines to hydo/workload/helper_drive.conf (the commented example there; hydo/onboard/MANIFEST.md, \"A client without code\"), then run `hydo onboard --auto` again";

/// A plan names a resource.
pub fn plan_has_resource(plan: &str) -> bool {
    plan.lines().any(|l| l.starts_with("resource "))
}

/// A hydo/ folder has something to drive: a resource of hydo-drive's plan, or hydo-sql's
/// workloads. A `helper_sql.conf` whose `workloads` line is empty names only the endpoints of
/// SQL checks (promise mining's, Milestone 560), which drive nothing.
pub fn folder_has_resource(hydo: &Path) -> bool {
    let plan = std::fs::read_to_string(hydo.join("workload/helper_drive.conf")).unwrap_or_default();
    plan_has_resource(&plan)
        || std::fs::read_to_string(hydo.join("workload/helper_sql.conf"))
            .is_ok_and(|c| !c.lines().any(|l| l.trim() == "workloads"))
}

fn env_of<'a>(s: &'a Svc, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|n| {
        s.env
            .iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    })
}

/// A SQL database's dialect and its DSN as the guest reaches it, from the image and its
/// environment (the official images' variables), and why.
pub(crate) fn sql_of(s: &Svc) -> Option<(&'static str, String, String)> {
    let img = image_name(&s.image);
    let host = host_of(s);
    let pct = |v: &str| -> String {
        v.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect()
    };
    // Milestone 437 (tentative number): pgvector's, PostGIS's and TimescaleDB's images are
    // PostgreSQL's with an extension (Chatwoot's `pgvector/pgvector:pg16`)
    if ["postgres", "pgvector", "postgis", "timescaledb"]
        .iter()
        .any(|k| img.contains(k))
        && !img.contains("exporter")
    {
        let user = env_of(s, &["POSTGRES_USER"]).unwrap_or("postgres");
        let pw = env_of(s, &["POSTGRES_PASSWORD"]).unwrap_or("");
        let db = env_of(s, &["POSTGRES_DB"]).unwrap_or(user);
        let port = s.port.unwrap_or(5432);
        let auth = if pw.is_empty() {
            pct(user)
        } else {
            format!("{}:{}", pct(user), pct(pw))
        };
        return Some((
            "postgres",
            format!("postgres://{auth}@{host}:{port}/{db}?sslmode=disable"),
            format!("PostgreSQL: hydo-sql's set and bank workloads in the database {db} as {user}"),
        ));
    }
    if ["mysql", "mariadb", "percona"]
        .iter()
        .any(|k| img.contains(k))
        && !img.contains("exporter")
    {
        let root_pw = env_of(s, &["MYSQL_ROOT_PASSWORD", "MARIADB_ROOT_PASSWORD"]);
        let empty_ok = env_of(
            s,
            &[
                "MYSQL_ALLOW_EMPTY_PASSWORD",
                "MARIADB_ALLOW_EMPTY_ROOT_PASSWORD",
            ],
        )
        .is_some();
        let user = env_of(s, &["MYSQL_USER", "MARIADB_USER"]);
        let upw = env_of(s, &["MYSQL_PASSWORD", "MARIADB_PASSWORD"]);
        let db = env_of(s, &["MYSQL_DATABASE", "MARIADB_DATABASE"]);
        let (u, pw) = match (user, upw, db) {
            // the image grants its user every right on its database only
            (Some(u), Some(p), Some(_)) => (u, p),
            _ => ("root", root_pw.unwrap_or("")),
        };
        if pw.is_empty() && !empty_ok && u == "root" {
            return None;
        }
        let db = db.unwrap_or("mysql");
        let port = s.port.unwrap_or(3306);
        return Some((
            "mysql",
            format!("{u}:{pw}@tcp({host}:{port})/{db}"),
            format!(
                "MySQL protocol: hydo-sql's set and bank workloads in the database {db} as {u}"
            ),
        ));
    }
    None
}

/// Which of the other drivers a service gets: the plan's lines, its readiness probe, and why.
fn broker_of(s: &Svc, svcs: &[Svc], top: &Path) -> Option<(Vec<String>, String, String)> {
    let img = image_name(&s.image);
    let host = host_of(s);
    let line = s.cmd.join(" ");
    if img == "nats" || img.starts_with("nats-") {
        // JetStream on the command line, or in the configuration file it names (found in the
        // repository by its name)
        let conf_js = opt(&s.cmd, &["--config", "-c"])
            .and_then(|c| {
                let name = Path::new(&c).file_name()?.to_os_string();
                let mut files = Vec::new();
                files_under(top, 3, &mut files);
                files
                    .into_iter()
                    .find(|f| f.file_name() == Some(name.as_os_str()))
            })
            .and_then(|f| std::fs::read_to_string(f).ok())
            .is_some_and(|t| t.contains("jetstream"));
        if !(conf_js || line.contains("-js") || line.contains("--jetstream")) {
            return None;
        }
        let port = s.port.unwrap_or(4222);
        let n = svcs.iter().filter(|x| image_name(&x.image) == img).count();
        let copies = if n >= 3 { 3 } else { 1 };
        return Some((
            vec![format!("  stream hydo {copies}")],
            format!("hydo-drive ready nats {host}:{port}"),
            format!("NATS JetStream: a file-stored stream with {copies} replica(s); a publish is acknowledged by the stream's answer"),
        ));
    }
    if img.contains("minio") && !img.ends_with("mc") {
        let ak = env_of(s, &["MINIO_ROOT_USER", "MINIO_ACCESS_KEY"]).unwrap_or("minioadmin");
        let sk = env_of(s, &["MINIO_ROOT_PASSWORD", "MINIO_SECRET_KEY"]).unwrap_or("minioadmin");
        let port = s.port.unwrap_or(9000);
        return Some((
            vec!["  bucket hydo".into(), format!("  keys {ak} {sk}")],
            format!("hydo-drive ready http {host}:{port} /minio/health/live"),
            "S3 (MinIO): a PUT with its body's SHA-256, read back byte for byte".into(),
        ));
    }
    if (img.contains("kafka")
        && !img.contains("ui")
        && !img.contains("connect")
        && !img.contains("rest")
        && !img.contains("exporter"))
        || img == "redpanda"
    {
        // Milestone 427: a node that reads a properties file of the repository (the Kafka
        // example's conf/server.properties) has its listeners there; the controller's listener
        // (9093 in KRaft) refuses a client's Metadata request
        let props = kafka_props(top);
        let setting = |envs: &[&str], key: &str| -> String {
            env_of(s, envs)
                .map(str::to_string)
                .or_else(|| prop_of(&props, key))
                .unwrap_or_default()
        };
        let adv = setting(
            &[
                "KAFKA_ADVERTISED_LISTENERS",
                "KAFKA_CFG_ADVERTISED_LISTENERS",
            ],
            "advertised.listeners",
        );
        let controllers = setting(
            &[
                "KAFKA_CONTROLLER_LISTENER_NAMES",
                "KAFKA_CFG_CONTROLLER_LISTENER_NAMES",
            ],
            "controller.listener.names",
        );
        let listeners = |text: &str| -> Vec<(String, String, u16)> {
            text.split(',')
                .filter_map(|l| {
                    let (name, hp) = l.trim().split_once("://")?;
                    let (h, p) = hp.rsplit_once(':')?;
                    if controllers.split(',').any(|c| c.trim() == name) {
                        return None;
                    }
                    Some((name.to_string(), h.to_string(), p.parse().ok()?))
                })
                .collect()
        };
        // the advertised listener that names the service, else the first; else the first
        // listener that is not the controller's
        let ports = listeners(&adv);
        let port = ports
            .iter()
            .find(|(_, h, _)| *h == s.name)
            .or(ports.first())
            .map(|x| x.2)
            .or_else(|| {
                listeners(&setting(
                    &["KAFKA_LISTENERS", "KAFKA_CFG_LISTENERS"],
                    "listeners",
                ))
                .first()
                .map(|x| x.2)
            })
            .or(s.port)
            .unwrap_or(9092);
        let n = svcs
            .iter()
            .filter(|x| {
                let i = image_name(&x.image);
                i == img
            })
            .count();
        let copies = if n >= 3 { 3 } else { 1 };
        let mut lines = vec![format!("  topic hydo {copies}")];
        // Milestone 429: Kafka does not call fsync by default, so a power cut of every replica
        // at once loses acknowledged records, as its documentation says; with a flush after each
        // message it does not (Redpanda syncs by default)
        let flush = setting(
            &[
                "KAFKA_LOG_FLUSH_INTERVAL_MESSAGES",
                "KAFKA_CFG_LOG_FLUSH_INTERVAL_MESSAGES",
            ],
            "log.flush.interval.messages",
        );
        if img != "redpanda" && flush != "1" {
            lines.push(format!("  documented cut {KAFKA_NO_FSYNC}"));
        }
        return Some((
            lines,
            format!("hydo-drive ready kafka {host}:{port}"),
            format!("Kafka: a topic of one partition with replication factor {copies}; a record is acknowledged by a produce with acks=all"),
        ));
    }
    None
}

/// The text of the repository's Kafka properties files (`*.properties` with a `listeners=`
/// line, at most three folders deep).
fn kafka_props(top: &Path) -> Vec<String> {
    let mut files = Vec::new();
    files_under(top, 3, &mut files);
    files.sort();
    files
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "properties"))
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .filter(|t| t.lines().any(|l| l.trim_start().starts_with("listeners=")))
        .collect()
}

/// The value of `key=` in the first properties text that has it.
fn prop_of(texts: &[String], key: &str) -> Option<String> {
    texts.iter().find_map(|t| {
        t.lines().find_map(|l| {
            l.trim()
                .strip_prefix(&format!("{key}="))
                .map(|v| v.trim().to_string())
        })
    })
}

/// Whether a service's environment names another service as a host: a word of a value
/// (`DB_HOST: database`, `postgres://u:p@db:5432/x`).
fn names_service(s: &Svc, name: &str) -> bool {
    s.env.iter().any(|(_, v)| {
        v.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
            .any(|w| w == name)
    })
}

/// A known web app's API with its sign-in: the plan's lines, the readiness probe, and why.
fn webapp_of(s: &Svc) -> Option<(u16, Vec<String>, String, String)> {
    let img = image_name(&s.image);
    let host = host_of(s);
    if img == "directus" {
        let port = s.port.unwrap_or(8055);
        let email = env_of(s, &["ADMIN_EMAIL"]).unwrap_or("admin@example.com");
        let pw = env_of(s, &["ADMIN_PASSWORD"]).unwrap_or("d1r3ctu5");
        return Some((
            port,
            vec![
                format!("  login POST /auth/login {{\"email\":\"{email}\",\"password\":\"{pw}\"}}"),
                "  token json data.access_token".into(),
                "  setup POST /collections {\"collection\":\"hydo_items\",\"schema\":{},\"meta\":{},\"fields\":[{\"field\":\"id\",\"type\":\"integer\",\"meta\":{\"hidden\":true},\"schema\":{\"is_primary_key\":true,\"has_auto_increment\":true}},{\"field\":\"v\",\"type\":\"string\",\"schema\":{}}]}".into(),
                "  write POST /items/hydo_items {\"v\":\"{v}\"}".into(),
                "  sid json data.id".into(),
                "  read /items/hydo_items/{sid}".into(),
                // Milestone 429: the list and its count, which Directus's data cache serves (the
                // example's finding: stale lists after Redis starts again from its snapshot)
                "  list /items/hydo_items?limit=-1&fields=id,v&meta=total_count".into(),
                "  count meta.total_count".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /server/ping"),
            "Directus: items of a collection of its own, signed in as the image's admin, read by id and in the collection's list with its count".into(),
        ));
    }
    if img.contains("paperless") {
        let port = s.port.unwrap_or(8000);
        let (Some(u), Some(p)) = (
            env_of(s, &["PAPERLESS_ADMIN_USER"]),
            env_of(s, &["PAPERLESS_ADMIN_PASSWORD"]),
        ) else {
            return None;
        };
        let basic = crate::htmlreport::base64(format!("{u}:{p}").as_bytes());
        return Some((
            port,
            vec![
                format!("  header Authorization: Basic {basic}"),
                "  write POST /api/documents/post_document/ multipart title={v} document=@{id}.txt".into(),
                "  sid json .".into(),
                "  read /api/documents/?title__iexact={v}".into(),
                "  ref results.0.id".into(),
                "  read /api/documents/{ref}/download/?original=true".into(),
                "  expect file".into(),
            ],
            format!("hydo-drive ready http {host}:{port}"),
            "Paperless-ngx: text documents uploaded as the image's admin, read back as the original's bytes after the consumption".into(),
        ));
    }
    if img == "immich-server" {
        let port = s.port.unwrap_or(2283);
        return Some((
            port,
            vec![
                "  setup POST /api/auth/admin-sign-up {\"email\":\"hydo@example.com\",\"password\":\"hydo-drive-1\",\"name\":\"hydo\"}".into(),
                "  login POST /api/auth/login {\"email\":\"hydo@example.com\",\"password\":\"hydo-drive-1\"}".into(),
                "  token json accessToken".into(),
                "  write POST /api/assets multipart deviceAssetId={id} deviceId=hydo-drive fileCreatedAt=2024-01-01T00:00:00.000Z fileModifiedAt=2024-01-01T00:00:00.000Z assetData=@{id}.png".into(),
                "  sid json id".into(),
                "  read /api/assets/{sid}/original".into(),
                "  expect file".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /api/server/ping"),
            "Immich: photos uploaded by an admin that init creates, read back as the original's bytes".into(),
        ));
    }
    if img == "n8n" {
        let port = s.port.unwrap_or(5678);
        return Some((
            port,
            vec![
                "  header browser-id: hydo-drive".into(),
                "  setup POST /rest/owner/setup {\"email\":\"hydo@example.com\",\"firstName\":\"hydo\",\"lastName\":\"drive\",\"password\":\"Hydo-drive-1\"}".into(),
                "  login POST /rest/login {\"emailOrLdapLoginId\":\"hydo@example.com\",\"password\":\"Hydo-drive-1\"}".into(),
                "  token cookie n8n-auth".into(),
                "  write POST /rest/workflows {\"name\":\"{v}\",\"nodes\":[],\"connections\":{},\"active\":false,\"settings\":{}}".into(),
                "  sid json data.id".into(),
                "  read /rest/workflows/{sid}".into(),
                "  list /rest/workflows".into(),
                // Milestone 429: a webhook's execution, which n8n answers before it ends (the
                // example's finding: executions left running for good after PostgreSQL
                // restarted): a workflow that answers with its execution's id, then waits 2 s
                format!("  setup POST /rest/workflows {N8N_JOB_WORKFLOW}"),
                "  keep wf data.id".into(),
                "  keep wfv data.versionId".into(),
                "  setup POST /rest/workflows/{wf}/activate {\"versionId\":\"{wfv}\"}".into(),
                "  job POST /webhook/hydo-drive {\"item\":\"{id}\"}".into(),
                "  jid json executionId".into(),
                "  status /rest/executions/{jid}".into(),
                "  done data.status success error crashed canceled".into(),
                "  ends 240".into(),
            ],
            // /healthz answers before n8n registers its routes (POST /rest/login was a 404);
            // /healthz/readiness waits for the database, the migrations and the routes
            format!("hydo-drive ready http {host}:{port} /healthz/readiness"),
            "n8n: workflows written by an owner that init creates, and a webhook's executions followed until they end".into(),
        ));
    }
    // Milestone 432 (tentative number): Mastodon's web service (Puma; not Sidekiq, whose command
    // names it, though the import gives it the image's port).
    // Its API needs an OAuth access token, which only the sign-in flow of an app or a Rails
    // console makes: `workload/first_drive_0_mastodon` makes a confirmed user with the plan's
    // token in the image (MASTODON_SIGNUP). Replies to one thread are the items, and the
    // thread's `replies_count` is compared with its replies (Status#increment_count!, the code of
    // the example's lost favourite counts)
    if img == "mastodon" && s.port.is_some() && !s.cmd.iter().any(|c| c.contains("sidekiq")) {
        let port = s.port.unwrap_or(3000);
        return Some((
            port,
            vec![
                format!("  header Authorization: Bearer {MASTODON_TOKEN}"),
                // production forces TLS: the headers of the proxy in front of it
                "  header X-Forwarded-Proto: https".into(),
                "  setup POST /api/v1/statuses {\"status\":\"hydo-drive's thread\"}".into(),
                "  keep thread id".into(),
                "  write POST /api/v1/statuses {\"status\":\"{v}\",\"in_reply_to_id\":\"{thread}\"}".into(),
                "  sid json id".into(),
                "  read /api/v1/statuses/{sid}".into(),
                "  aggregate /api/v1/statuses/{thread} replies_count".into(),
                "  children /api/v1/statuses/{thread}/context descendants".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /health"),
            "Mastodon: replies to one thread, posted through its API by a user that first_drive_0_mastodon makes with a fixed token; the thread's replies_count is compared with its replies".into(),
        ));
    }
    // Milestone 434: Rocket.Chat's REST API. Its sign-in answers a user id and a token, which
    // every later request sends in the headers X-User-Id and X-Auth-Token. Messages go to the
    // room GENERAL, which every workspace has, each with the item's id as its `_id`, and the
    // room's message count `msgs` is compared with its messages (the example's finding: a send
    // that failed after its insert stayed in the room and was never counted). The admin comes
    // from the service's environment ([`ROCKETCHAT_ENV`], which `--auto` adds when it is missing)
    if img == "rocket.chat" {
        let port = s.port.unwrap_or(3000);
        let user = env_of(s, &["ADMIN_USERNAME"]).unwrap_or(ROCKETCHAT_ENV[0].1);
        let pw = env_of(s, &["ADMIN_PASS"]).unwrap_or(ROCKETCHAT_ENV[1].1);
        return Some((
            port,
            vec![
                format!("  login POST /api/v1/login {{\"user\":\"{user}\",\"password\":\"{pw}\"}}"),
                "  token json data.userId as X-User-Id".into(),
                "  token json data.authToken as X-Auth-Token".into(),
                "  write POST /api/v1/chat.sendMessage {\"message\":{\"_id\":\"{id}\",\"rid\":\"GENERAL\",\"msg\":\"{v}\"}}".into(),
                "  sid client".into(),
                "  read /api/v1/chat.getMessage?msgId={id}".into(),
                "  aggregate /api/v1/channels.info?roomId=GENERAL channel.msgs".into(),
                "  children /api/v1/channels.messages?roomId=GENERAL&count=1000 messages".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /api/info"),
            "Rocket.Chat: messages in the room GENERAL, sent through its REST API by the admin of the service's environment, signed in with X-User-Id and X-Auth-Token; the room's message count is compared with its messages".into(),
        ));
    }
    // Milestone 437 (tentative number): Vaultwarden's Bitwarden API. An account comes from the
    // registration without e-mail (the server answers the verification token itself when it
    // sends no mail), the sign-in is an OAuth form, and each vault item names the account's id
    // (`encryptedFor`), which the profile gives. The server stores a client's encrypted
    // strings without reading them, so the item's name is one in their shape that holds the
    // item's value; its notes hold the value alone, for the vault's list, whose words are
    // whole strings. Every request carries a Bitwarden client's version header, without which
    // Vaultwarden logs an ERROR
    if s.image.contains("vaultwarden") {
        let port = s.port.unwrap_or(80);
        const ENC: &str = "2.aHlkbw==|";
        const MAC: &str = "|bWFj";
        return Some((
            port,
            vec![
                "  header Bitwarden-Client-Version: 2026.11.0".into(),
                "  setup POST /identity/accounts/register/send-verification-email {\"email\":\"hydo-drive@example.com\",\"name\":\"hydo-drive\"}".into(),
                "  keep tok .".into(),
                format!("  setup POST /identity/accounts/register/finish {{\"email\":\"hydo-drive@example.com\",\"emailVerificationToken\":\"{{tok}}\",\"name\":\"hydo-drive\",\"kdf\":0,\"kdfIterations\":600000,\"key\":\"{ENC}aHlkbyB1c2VyIGtleQ=={MAC}\",\"masterPasswordHash\":\"hydo-drive-master-password-hash\",\"masterPasswordHint\":\"\",\"keys\":{{\"publicKey\":\"aHlkbyBwdWJsaWMga2V5\",\"encryptedPrivateKey\":\"{ENC}aHlkbyBwcml2YXRlIGtleQ=={MAC}\"}}}}"),
                "  login POST /identity/connect/token form grant_type=password&username=hydo-drive%40example.com&password=hydo-drive-master-password-hash&scope=api%20offline_access&client_id=web&device_type=9&device_identifier=6f0a5b5e-2a1c-4c2f-9a55-0d6e3b7c1a11&device_name=hydo-drive".into(),
                "  token json access_token".into(),
                "  setup GET /api/accounts/profile".into(),
                "  keep uid id".into(),
                format!("  write POST /api/ciphers {{\"type\":1,\"name\":\"{ENC}{{v}}{MAC}\",\"notes\":\"{{v}}\",\"favorite\":false,\"reprompt\":0,\"encryptedFor\":\"{{uid}}\",\"login\":{{\"username\":\"{ENC}dXNlcg=={MAC}\",\"password\":\"{ENC}cHc={MAC}\",\"uris\":[]}}}}"),
                "  sid json id".into(),
                "  read /api/ciphers/{sid}".into(),
                "  list /api/ciphers".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /alive"),
            "Vaultwarden: vault items saved through the Bitwarden API by an account that init registers and signs in with an OAuth form, read by id and in the vault's list".into(),
        ));
    }
    // Milestone 445 (tentative number): Listmonk's subscribers, as the administrator of the
    // service's environment ([`LISTMONK_ENV`], which `--auto` sets when the Compose file leaves
    // it empty: Listmonk creates that user at its first start). The sign-in is the login page's
    // form, which answers with a redirect and the `session` cookie that the API takes
    if img == "listmonk" {
        let port = s.port.unwrap_or(9000);
        let user = env_of(s, &["LISTMONK_ADMIN_USER"]).unwrap_or(LISTMONK_ENV[0].1);
        let pw = env_of(s, &["LISTMONK_ADMIN_PASSWORD"]).unwrap_or(LISTMONK_ENV[1].1);
        return Some((
            port,
            vec![
                format!("  login POST /admin/login form username={}&password={}&next=%2Fadmin", form_value(user), form_value(pw)),
                "  token cookie session".into(),
                "  write POST /api/subscribers {\"email\":\"{id}@example.com\",\"name\":\"{v}\",\"status\":\"enabled\"}".into(),
                "  sid json data.id".into(),
                "  read /api/subscribers/{sid}".into(),
                "  list /api/subscribers?per_page=all".into(),
                "  count data.total".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /health"),
            "Listmonk: subscribers added through its API by the administrator of the service's environment, signed in with the login form's session cookie, read by id and in the subscribers' list with its count".into(),
        ));
    }
    // Milestone 445 (tentative number): Mealie's recipes, as the default administrator that a
    // new Mealie has (its documentation's "Default credentials"), signed in with the token
    // form of its API
    if img == "mealie" {
        let port = s.port.unwrap_or(9000);
        return Some((
            port,
            vec![
                "  login POST /api/auth/token form username=changeme%40example.com&password=MyPassword".into(),
                "  token json access_token".into(),
                "  write POST /api/recipes {\"name\":\"{v}\"}".into(),
                "  sid json .".into(),
                "  read /api/recipes/{sid}".into(),
                "  list /api/recipes?perPage=-1".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /api/app/about"),
            "Mealie: recipes saved through its API by the default administrator of a new Mealie, read by their slug and in the recipes' list".into(),
        ));
    }
    // Milestone 445 (tentative number): Linkding's bookmarks through its REST API, which takes
    // only an API token: `workload/first_drive_0_linkding` makes a superuser with the plan's
    // token in the image, with Django's shell, as the Linkding example's client does
    if img == "linkding" {
        let port = s.port.unwrap_or(9090);
        return Some((
            port,
            vec![
                format!("  header Authorization: Bearer {LINKDING_TOKEN}"),
                "  write POST /api/bookmarks/ {\"url\":\"https://example.com/{id}\",\"title\":\"{v}\"}".into(),
                "  sid json id".into(),
                "  read /api/bookmarks/{sid}/".into(),
                "  list /api/bookmarks/?limit=1000".into(),
                "  count count".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /health"),
            "Linkding: bookmarks saved through its REST API with a token that first_drive_0_linkding makes, read by id and in the bookmarks' list with its count".into(),
        ));
    }
    // Milestone 445 (tentative number): ntfy's messages, each published to a topic of its own
    // and read back with a poll of the topic. Without a cache file ntfy keeps its messages in
    // memory, and its documentation says that a restart loses them (docs/config.md, "Message
    // cache"): that loss is a documented one
    if img == "ntfy" {
        let port = s.port.unwrap_or(80);
        let cached = env_of(s, &["NTFY_CACHE_FILE"]).is_some()
            || s.cmd
                .iter()
                .any(|c| c.contains("--cache-file") || c == "-C");
        let mut lines = vec![
            "  write PUT /hydo-{id} {v}".to_string(),
            "  sid client".into(),
            "  read /hydo-{id}/json?poll=1&since=all".into(),
        ];
        if !cached {
            lines.push("  documented kill,stop,restart,cut,power-loss ntfy keeps its messages in memory without a cache file, and its documentation says that a restart loses them (docs/config.md, \"Message cache\")".into());
        }
        return Some((
            port,
            lines,
            format!("hydo-drive ready http {host}:{port} /v1/health"),
            format!(
                "ntfy: messages published to a topic of their own and read back with a poll of the topic{}",
                if cached {
                    ""
                } else {
                    "; without a cache file a restart loses them, a loss that its documentation names"
                }
            ),
        ));
    }
    // Milestone 445 (tentative number): Windmill's variables, as the first superadmin that a
    // new Windmill has (its documentation's `admin@windmill.dev`), in the workspace `admins`;
    // the server only (its workers run jobs and serve no API)
    if img == "windmill" && env_of(s, &["MODE"]) == Some("server") {
        let port = s.port.unwrap_or(8000);
        return Some((
            port,
            vec![
                "  login POST /api/auth/login {\"email\":\"admin@windmill.dev\",\"password\":\"changeme\"}".into(),
                "  token json .".into(),
                "  write POST /api/w/admins/variables/create {\"path\":\"u/admin/hydo_{id}\",\"value\":\"{v}\",\"is_secret\":false,\"description\":\"hydo-drive\"}".into(),
                "  sid client".into(),
                "  read /api/w/admins/variables/get/u/admin/hydo_{id}".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /api/version"),
            "Windmill: variables saved through its API in the workspace admins by the first superadmin of a new Windmill".into(),
        ));
    }
    if img.starts_with("mattermost") {
        let port = s.port.unwrap_or(8065);
        return Some((
            port,
            vec![
                "  setup POST /api/v4/users {\"email\":\"hydo@example.com\",\"username\":\"hydo\",\"password\":\"Hydo-drive-1!\"}".into(),
                "  login POST /api/v4/users/login {\"login_id\":\"hydo\",\"password\":\"Hydo-drive-1!\"}".into(),
                "  token header Token".into(),
                // Milestone 429: posts in one channel while its header changes, and the channel's
                // message count against its posts (the example's finding: a header change
                // wrote back an old TotalMsgCount)
                "  setup POST /api/v4/teams {\"name\":\"hydo\",\"display_name\":\"hydo\",\"type\":\"O\"}".into(),
                "  keep team id".into(),
                "  setup POST /api/v4/channels {\"team_id\":\"{team}\",\"name\":\"hydo\",\"display_name\":\"hydo\",\"type\":\"O\"}".into(),
                "  keep channel id".into(),
                "  write POST /api/v4/posts {\"channel_id\":\"{channel}\",\"message\":\"{v}\"}".into(),
                "  sid json id".into(),
                "  read /api/v4/posts/{sid}".into(),
                "  patch PUT /api/v4/channels/{channel}/patch {\"header\":\"{v}\"}".into(),
                "  aggregate /api/v4/channels/{channel} total_msg_count".into(),
                "  children /api/v4/channels/{channel}/posts?per_page=200 order".into(),
            ],
            format!("hydo-drive ready http {host}:{port} /api/v4/system/ping"),
            "Mattermost: posts in a channel of the first user, whom init creates, while the channel's header changes; the channel's message count is compared with its posts".into(),
        ));
    }
    None
}

const REDIS_IMAGES: &[&str] = &["redis", "valkey", "keydb", "dragonfly", "garnet", "redict"];

fn str_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The services of a manifest's text.
pub fn services(text: &str) -> Result<Vec<Svc>, String> {
    let v = hydo_manifest::yaml::parse_yaml(text, "hydo.yaml").map_err(|e| e.message)?;
    let mut o = Vec::new();
    for s in v
        .get("services")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let name = s.get("name").and_then(str_of).unwrap_or_default();
        let image = s
            .get("image_ref")
            .and_then(str_of)
            .or_else(|| s.get("image").and_then(str_of))
            .unwrap_or_default();
        let cmd = match s.get("cmd") {
            Some(Value::Array(a)) => a.iter().filter_map(str_of).collect(),
            Some(Value::String(c)) => c.split_whitespace().map(str::to_string).collect(),
            _ => Vec::new(),
        };
        let mut env: Vec<(String, String)> = match s.get("env") {
            Some(Value::Object(m)) => m
                .iter()
                .filter_map(|(k, v)| str_of(v).map(|v| (k.clone(), v)))
                .collect(),
            _ => Vec::new(),
        };
        // Milestone 499 (tentative number): a variable `X_FILE` that names a mounted file of the
        // root's texts (a Compose secret, `POSTGRES_PASSWORD_FILE: /run/secrets/db_password`)
        // gives `X` that file's value, so that hydo-sql signs in with Wakapi's database password
        let texts = v["root"]["text"].as_object().cloned().unwrap_or_default();
        let mounts = s
            .get("mounts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut more = Vec::new();
        for (k, path) in &env {
            let Some(base) = k.strip_suffix("_FILE") else {
                continue;
            };
            if env.iter().any(|(x, _)| x == base) {
                continue;
            }
            let value = mounts
                .iter()
                .find(|m| m["dst"].as_str() == Some(path.as_str()))
                .and_then(|m| m["src"].as_str())
                .and_then(|src| texts.get(src))
                .and_then(str_of);
            if let Some(value) = value {
                more.push((base.to_string(), value.trim_end().to_string()));
            }
        }
        env.extend(more);
        let port = s.get("port").and_then(Value::as_u64).map(|p| p as u16);
        o.push(Svc {
            name,
            image,
            cmd,
            env,
            addr: s.get("addr").and_then(str_of),
            port,
            job: s.get("job").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    Ok(o)
}

fn image_name(image: &str) -> String {
    // ghcr.io/dragonflydb/dragonfly:v2.1.0@sha256:... -> dragonfly
    let no_digest = image.split('@').next().unwrap_or(image);
    let last = no_digest.rsplit('/').next().unwrap_or(no_digest);
    last.split(':').next().unwrap_or(last).to_ascii_lowercase()
}

/// The value of a command-line option: `--opt v`, `--opt=v`, or `opt v` (a config line).
fn opt(cmd: &[String], names: &[&str]) -> Option<String> {
    for (i, a) in cmd.iter().enumerate() {
        for n in names {
            if a == n {
                return cmd.get(i + 1).cloned();
            }
            if let Some(v) = a.strip_prefix(&format!("{n}=")) {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn host_of(s: &Svc) -> String {
    s.addr.clone().unwrap_or_else(|| "127.0.0.1".to_string())
}

/// n8n's workflow for the jobs of Milestone 429: a webhook answered by a Respond to Webhook node
/// with the execution's id, then a Wait of 2 s, which n8n saves as a waiting execution.
const N8N_JOB_WORKFLOW: &str = r#"{"name":"hydo-drive jobs","active":false,"settings":{"executionOrder":"v1"},"nodes":[{"parameters":{"httpMethod":"POST","path":"hydo-drive","responseMode":"responseNode","options":{}},"id":"00000000-0000-4000-8000-00000000d001","name":"Webhook","type":"n8n-nodes-base.webhook","typeVersion":2.1,"position":[0,0],"webhookId":"00000000-0000-4000-8000-00000000d0a1"},{"parameters":{"respondWith":"json","responseBody":"={\"executionId\":\"{{ $execution.id }}\"}","options":{}},"id":"00000000-0000-4000-8000-00000000d002","name":"Respond","type":"n8n-nodes-base.respondToWebhook","typeVersion":1.1,"position":[200,0]},{"parameters":{"resume":"timeInterval","amount":2,"unit":"seconds"},"id":"00000000-0000-4000-8000-00000000d003","name":"Wait","type":"n8n-nodes-base.wait","typeVersion":1.1,"position":[400,0],"webhookId":"00000000-0000-4000-8000-00000000d0a3"},{"parameters":{},"id":"00000000-0000-4000-8000-00000000d004","name":"Done","type":"n8n-nodes-base.noOp","typeVersion":1,"position":[600,0]}],"connections":{"Webhook":{"main":[[{"node":"Respond","type":"main","index":0}]]},"Respond":{"main":[[{"node":"Wait","type":"main","index":0}]]},"Wait":{"main":[[{"node":"Done","type":"main","index":0}]]}}}"#;

/// A Redis-compatible store's driver: its port, `reply` or `save`, the service it is a replica
/// of, why, and the loss its settings document (Milestone 429).
type RedisOf = (u16, &'static str, Option<String>, String, Option<String>);

/// The documented losses that `hydo onboard --auto` knows by default (Milestone 429): the
/// `documented` lines of the plan, and the reasons of `hydo/known-findings.yaml`.
pub const KAFKA_NO_FSYNC: &str = "Kafka does not call fsync by default and relies on replication (docs/operations/hardware-and-os.md: \"We recommend using the default flush settings which disable application fsync entirely\"), so a power cut of every replica at once loses acknowledged records";
pub const REDIS_EVERYSEC: &str = "appendfsync everysec: Redis documents the loss of up to one second of writes when the machine loses its power";

/// Whether a Redis-compatible store's command line asks for a password (`--requirepass`).
fn redis_with_password(s: &Svc) -> bool {
    let img = image_name(&s.image);
    REDIS_IMAGES.iter().any(|k| img.contains(*k)) && s.cmd.iter().any(|a| a.contains("requirepass"))
}

/// A Redis-compatible store's driver, or None.
fn redis_of(s: &Svc) -> Option<RedisOf> {
    let img = image_name(&s.image);
    let kind = REDIS_IMAGES.iter().find(|k| img.contains(*k))?;
    // Milestone 499 (tentative number): a store that asks for a password (`redis-server
    // --requirepass ...`, Ghostfolio's) answers hydo-drive's PING and writes with NOAUTH, and
    // hydo-drive sends no AUTH: its readiness check is the import's (`redis-cli --pass`), and
    // it gets no workload of its own. Before, its probe never passed and the run stopped
    if redis_with_password(s) {
        return None;
    }
    let port = s
        .port
        .or_else(|| opt(&s.cmd, &["--port", "port"]).and_then(|p| p.parse().ok()))
        .unwrap_or(6379);
    let line = s.cmd.join(" ");
    let fsync_always = opt(&s.cmd, &["--appendfsync", "appendfsync"]).as_deref() == Some("always")
        && opt(&s.cmd, &["--appendonly", "appendonly"]).as_deref() == Some("yes");
    let commit_wait = line.contains("--aof-commit-wait");
    // Milestone 429: the append-only file with its default sync once a second, the setting
    // that Redis's documentation recommends: a client takes the write's answer, and the loss of
    // the last second at a power loss is documented
    let aof = opt(&s.cmd, &["--appendonly", "appendonly"]).as_deref() == Some("yes");
    let everysec = aof
        && matches!(
            opt(&s.cmd, &["--appendfsync", "appendfsync"]).as_deref(),
            None | Some("everysec")
        );
    let mut documented = None;
    let (ack, why) = if fsync_always || commit_wait {
        (
            "reply",
            "its command line syncs every write, so the write's answer is the acknowledgement",
        )
    } else if everysec && !commit_wait {
        documented = Some(REDIS_EVERYSEC.to_string());
        (
            "reply",
            "its append-only file syncs once a second, so the write's answer is the acknowledgement, and a power loss may lose the last second, as documented",
        )
    } else {
        ("save", "its command line does not sync every write, so the answer of SAVE after the write is the acknowledgement")
    };
    let replica = opt(
        &s.cmd,
        &["--replicaof", "replicaof", "--slaveof", "slaveof"],
    )
    .map(|v| v.split([':', ' ']).next().unwrap_or("").to_string())
    .filter(|v| !v.is_empty());
    Some((
        port,
        ack,
        replica,
        format!("{kind} (Redis protocol): {why}"),
        documented,
    ))
}

/// Repository files worth reading, without vendored and built trees.
fn files_under(top: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(top) else {
        return;
    };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if n.starts_with('.')
            || [
                "node_modules",
                "vendor",
                "target",
                "dist",
                "build",
                "hydo",
                "hydo-out",
                "images",
            ]
            .contains(&n)
        {
            continue;
        }
        if p.is_dir() {
            if depth > 0 {
                files_under(&p, depth - 1, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// Milestone 503 (tentative number): an OpenAPI description that the code writes in its
/// comments, as swagger-jsdoc reads it: each JSDoc block (`/** ... */`) of a JavaScript or
/// TypeScript file whose first tag is `@swagger` or `@openapi` holds YAML, whose keys that start
/// with `/` are paths and whose other keys (`components`) are merged into the description. The
/// server's path comes from the swagger-jsdoc definition (`servers: [{ url: '/api' }]`, else
/// `basePath`). Planka writes its whole API this way and builds the file only in its release.
/// None with fewer than three operations.
pub fn jsdoc_spec(top: &Path) -> Option<Value> {
    let mut all = Vec::new();
    files_under(top, 8, &mut all);
    let js = |p: &PathBuf| {
        p.extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| matches!(x, "js" | "ts" | "mjs" | "cjs" | "jsx" | "tsx"))
    };
    let mut paths = Map::new();
    let mut rest = Map::new();
    let mut base: Option<String> = None;
    let mut secured = false;
    let server =
        regex::Regex::new(r#"servers\s*:\s*\[\s*\{\s*url\s*:\s*['"`]([^'"`]+)['"`]"#).ok()?;
    let base_path = regex::Regex::new(r#"basePath\s*:\s*['"`]([^'"`]+)['"`]"#).ok()?;
    for f in all.iter().filter(|p| js(p)).take(6000) {
        if std::fs::metadata(f).map(|m| m.len()).unwrap_or(u64::MAX) > 512_000 {
            continue;
        }
        let Ok(t) = std::fs::read_to_string(f) else {
            continue;
        };
        if base.is_none() && (t.contains("swaggerDefinition") || t.contains("definition:")) {
            base = server
                .captures(&t)
                .or_else(|| base_path.captures(&t))
                .map(|c| c[1].to_string());
            // the definition's security, which every operation without its own needs
            secured |= t.contains("securitySchemes") && t.contains("security:");
        }
        if !t.contains("@swagger") && !t.contains("@openapi") {
            continue;
        }
        let mut k = 0;
        while let Some(open) = t[k..].find("/**") {
            let start = k + open + 3;
            let Some(close) = t[start..].find("*/") else {
                break;
            };
            let block = &t[start..start + close];
            k = start + close + 2;
            let lines: Vec<&str> = block
                .lines()
                .map(|l| {
                    let l = l.trim_start();
                    let l = l.strip_prefix('*').unwrap_or(l);
                    l.strip_prefix(' ').unwrap_or(l)
                })
                .collect();
            let Some(tag) = lines
                .iter()
                .position(|l| l.trim() == "@swagger" || l.trim() == "@openapi")
            else {
                continue;
            };
            let yaml = lines[tag + 1..].join("\n");
            let Ok(Value::Object(m)) = hydo_compose::openapi::load_spec(&yaml) else {
                continue;
            };
            for (key, v) in m {
                if key.starts_with('/') {
                    match (paths.get_mut(&key), v) {
                        (Some(Value::Object(have)), Value::Object(more)) => have.extend(more),
                        (_, v) => {
                            paths.insert(key, v);
                        }
                    }
                } else {
                    match (rest.get_mut(&key), v) {
                        (Some(Value::Object(have)), Value::Object(more)) => {
                            for (k2, v2) in more {
                                match (have.get_mut(&k2), v2) {
                                    (Some(Value::Object(h2)), Value::Object(m2)) => h2.extend(m2),
                                    (_, v2) => {
                                        have.insert(k2, v2);
                                    }
                                }
                            }
                        }
                        (_, v) => {
                            rest.insert(key, v);
                        }
                    }
                }
            }
        }
    }
    let ops: usize = paths
        .values()
        .filter_map(Value::as_object)
        .map(|o| o.len())
        .sum();
    if ops < 3 {
        return None;
    }
    let mut spec = Map::new();
    spec.insert("openapi".into(), Value::from("3.0.0"));
    for (k, v) in rest {
        if k != "paths" && k != "openapi" {
            spec.insert(k, v);
        }
    }
    if let Some(b) = base {
        spec.insert("servers".into(), serde_json::json!([{ "url": b }]));
    }
    if secured {
        spec.insert("security".into(), serde_json::json!([{ "definition": [] }]));
    }
    spec.insert("paths".into(), Value::Object(paths));
    Some(Value::Object(spec))
}

/// The OpenAPI descriptions of a repository: the files named after OpenAPI or Swagger first,
/// then (Milestone 445, tentative number) any other JSON or YAML file whose top level starts
/// with the `openapi` or `swagger` key (Karakeep's `packages/open-api/karakeep-openapi-spec.json`).
pub fn openapi_files(top: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    files_under(top, 5, &mut all);
    let mut named = Vec::new();
    let mut by_key = Vec::new();
    for p in all {
        let n = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !(n.ends_with(".json") || n.ends_with(".yaml") || n.ends_with(".yml")) {
            continue;
        }
        if n.starts_with("openapi") || n.starts_with("swagger") {
            named.push(p);
        } else if openapi_head(&p) {
            by_key.push(p);
        }
    }
    named.extend(by_key);
    named
}

/// Whether a JSON or YAML file declares an OpenAPI or Swagger description at its top level:
/// `"openapi":` among the first keys of a JSON object, or a line `openapi:` or `swagger:` in
/// the first lines of a YAML document.
fn openapi_head(p: &Path) -> bool {
    use std::io::Read;
    let Ok(f) = std::fs::File::open(p) else {
        return false;
    };
    let mut head = Vec::new();
    if f.take(2048).read_to_end(&mut head).is_err() {
        return false;
    }
    let t = String::from_utf8_lossy(&head);
    let trimmed = t.trim_start();
    if let Some(rest) = trimmed.strip_prefix('{') {
        // a key of the outer object, before any nested one
        let outer = rest.split('{').next().unwrap_or("");
        if outer.contains("\"openapi\"") || outer.contains("\"swagger\"") {
            return true;
        }
        // Milestone 496 (tentative number): a description whose writer sorted its keys has
        // `openapi` last (Metabase's `docs/api.json` starts with `components`): when the first
        // key is one of OpenAPI's, the key may come anywhere
        let first = outer.trim().trim_start_matches('"');
        let openapi_key = [
            "components",
            "paths",
            "info",
            "servers",
            "tags",
            "security",
            "externalDocs",
            "webhooks",
            "jsonSchemaDialect",
        ]
        .iter()
        .any(|k| first.starts_with(&format!("{k}\"")));
        return openapi_key && openapi_key_anywhere(p);
    }
    t.lines()
        .take(40)
        .any(|l| l.starts_with("openapi:") || l.starts_with("swagger:"))
}

/// Whether a JSON file names the key `openapi` or `swagger` with a version (`"openapi" :
/// "3.1.0"`) after a comma or a brace, anywhere: the outer object's key, whose place a writer that
/// sorts the keys puts after `components` and `info`. Files over 64 MiB are not read.
fn openapi_key_anywhere(p: &Path) -> bool {
    if std::fs::metadata(p).map(|m| m.len()).unwrap_or(u64::MAX) > 64 << 20 {
        return false;
    }
    let Ok(t) = std::fs::read_to_string(p) else {
        return false;
    };
    let re =
        regex::Regex::new(r#"[,{]\s*"(openapi|swagger)"\s*:\s*"[23]\."#).expect("a fixed pattern");
    re.is_match(&t)
}

fn resolve<'a>(spec: &'a Value, v: &'a Value) -> &'a Value {
    let mut cur = v;
    for _ in 0..8 {
        match cur.get("$ref").and_then(Value::as_str) {
            Some(r) if r.starts_with("#/") => {
                let mut x = spec;
                for part in r[2..].split('/') {
                    x = x
                        .get(part.replace("~1", "/").replace("~0", "~"))
                        .unwrap_or(&Value::Null);
                }
                cur = x;
            }
            _ => return cur,
        }
    }
    cur
}

/// A JSON body for a schema: string fields hold `{v}` (an id-like field `{id}`), numbers 1,
/// booleans true, enumerations their first value, examples as given.
///
/// Milestone 495 (tentative number): an object takes its required fields, and of the others
/// only those that a client sets. The server sets a `readOnly` field, the item's own numeric
/// `id`, a time named like `created` or `updated_at`, and a field whose description says that it
/// cannot be changed. An optional nested object, an optional text with a format (a time, a
/// UUID), and an optional text too short for the item's value are left out as well. A nested
/// object takes only its required fields. Vikunja refused its label with all of its fields
/// filled (`400 Invalid model provided`): the times `created` and `updated` held text, and
/// `hex_color` allows 7 characters.
fn body_for(spec: &Value, schema: &Value, depth: usize) -> Value {
    let s = resolve(spec, schema);
    if let Some(e) = s.get("example") {
        if !e.is_object() {
            return e.clone();
        }
    }
    if let Some(Value::Array(e)) = s.get("enum") {
        if let Some(f) = e.first() {
            return f.clone();
        }
    }
    if let Some(Value::Array(all)) = s.get("allOf") {
        let mut m = Map::new();
        for a in all {
            match body_for(spec, a, depth) {
                Value::Object(o) => m.extend(o),
                // Milestone 501 (tentative number): Swagger's `allOf` of one `$ref` that gives a
                // value a description (Vikunja's `repeat_mode`, an enumeration of numbers)
                other if all.len() == 1 => return other,
                _ => {}
            }
        }
        return Value::Object(m);
    }
    for k in ["oneOf", "anyOf"] {
        if let Some(Value::Array(a)) = s.get(k) {
            if let Some(f) = a.first() {
                return body_for(spec, f, depth);
            }
        }
    }
    let ty = schema_type(s);
    match ty.as_deref().unwrap_or(if s.get("properties").is_some() {
        "object"
    } else {
        "string"
    }) {
        "object" if depth < 4 => {
            let props = s
                .get("properties")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let req: Vec<String> = s
                .get("required")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let mut m = Map::new();
            for (k, p) in &props {
                let rp = resolve(spec, p);
                let required = req.contains(k);
                let ro = rp.get("readOnly").and_then(Value::as_bool).unwrap_or(false)
                    || all_of(spec, rp)
                        .iter()
                        .any(|x| x.get("readOnly").and_then(Value::as_bool) == Some(true));
                if ro || (!required && (!req.is_empty() || depth > 0)) {
                    continue;
                }
                if !required && !client_sets(spec, k, rp) {
                    continue;
                }
                let v = if schema_type(rp).as_deref() == Some("string")
                    && rp.get("enum").is_none()
                    && rp.get("format").and_then(Value::as_str).is_none()
                {
                    let short = rp
                        .get("maxLength")
                        .and_then(Value::as_u64)
                        .filter(|n| *n < VALUE_ROOM);
                    match short {
                        // a required text too short for the item's value: its example, else
                        // as many `x` as it needs
                        Some(_) if rp.get("example").is_some_and(Value::is_string) => {
                            rp["example"].clone()
                        }
                        Some(n) => Value::String(
                            "x".repeat(
                                rp.get("minLength")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(1)
                                    .clamp(1, n.max(1)) as usize,
                            ),
                        ),
                        None => Value::String(if k == "id" || k.ends_with("_id") {
                            "{id}".into()
                        } else {
                            "{v}".into()
                        }),
                    }
                } else {
                    body_for(spec, p, depth + 1)
                };
                m.insert(k.clone(), v);
            }
            Value::Object(m)
        }
        "object" => Value::Object(Map::new()),
        "array" => Value::Array(Vec::new()),
        "integer" | "number" => Value::from(1),
        "boolean" => Value::Bool(true),
        _ => match s.get("format").and_then(Value::as_str) {
            Some("date-time") => Value::String("2026-01-01T00:00:00Z".into()),
            Some("date") => Value::String("2026-01-01".into()),
            Some("time") => Value::String("00:00:00".into()),
            Some("email") => Value::String("{id}@example.com".into()),
            Some("uri" | "url") => Value::String("https://{id}.example.com".into()),
            Some("uuid") => Value::String("00000000-0000-4000-8000-000000000001".into()),
            _ => Value::String("{v}".into()),
        },
    }
}

/// The room that a text needs for the item's value `{v}` (`hydo-r12-3456`, 14 characters): a
/// text whose `maxLength` is less is too short for it.
const VALUE_ROOM: u64 = 16;

/// A schema's type: `type`, or the first type but `null` of a list of types.
fn schema_type(s: &Value) -> Option<String> {
    s.get("type").and_then(|t| match t {
        Value::String(x) => Some(x.clone()),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .find(|x| *x != "null")
            .map(str::to_string),
        _ => None,
    })
}

/// The parts of a schema's `allOf`, resolved (Swagger's way to give a `$ref` a description).
fn all_of<'a>(spec: &'a Value, s: &'a Value) -> Vec<&'a Value> {
    s.get("allOf")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|x| resolve(spec, x)).collect())
        .unwrap_or_default()
}

/// Milestone 495 (tentative number): whether a client sets an optional field `k` of a create's
/// body. The server sets the item's own numeric id, a time named like `created`, `updated_at`
/// or `lastModified`, and a field whose description says that it cannot be changed or is
/// read-only. An optional nested object (another item, such as the user who made it), a text
/// with a format (a time, a UUID, an address) and a text too short for the item's value are
/// left out too.
fn client_sets(spec: &Value, k: &str, p: &Value) -> bool {
    let n: String = k
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    let ty = schema_type(p);
    if n == "id" && matches!(ty.as_deref(), Some("integer" | "number")) {
        return false;
    }
    if server_time(&n) {
        return false;
    }
    // Milestone 496 (tentative number): an optional field that names another item by its id
    // (Vikunja's project's `parent_project_id`: the item 1 may not be there), an optional flag
    // (`is_archived: true` would archive the new item; the server's default stays), and an
    // optional list
    let reference = n != "id" && (k.ends_with("_id") || k.ends_with("Id") || k.ends_with("ID"));
    if reference || matches!(ty.as_deref(), Some("boolean" | "array")) {
        return false;
    }
    let desc = p
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if [
        "cannot change",
        "can't change",
        "cannot be changed",
        "can not be changed",
        "read-only",
        "read only",
        "set by the server",
        "generated by the server",
        "server-generated",
        "set automatically",
        "automatically set",
        // Milestone 501 (tentative number): Vikunja's task's `done_at`, `index` and counts
        "cannot be set",
        "system-controlled",
        "calculated",
        "computed",
        "only present when",
        "only be populated",
    ]
    .iter()
    .any(|w| desc.contains(w))
    {
        return false;
    }
    // Milestone 501 (tentative number): a text named like a time (`due_date`, `startedAt`,
    // `end_time`) without a format, which the item's value cannot fill, and a count
    if ty.as_deref() == Some("string") && p.get("enum").is_none() && time_name(k) {
        return false;
    }
    if n.ends_with("count") && matches!(ty.as_deref(), Some("integer" | "number")) {
        return false;
    }
    let object = ty.as_deref() == Some("object")
        || p.get("properties").is_some()
        || all_of(spec, p)
            .iter()
            .any(|x| schema_type(x).as_deref() == Some("object") || x.get("properties").is_some());
    if object {
        return false;
    }
    if ty.as_deref() == Some("string") && p.get("enum").is_none() {
        if p.get("format").and_then(Value::as_str).is_some() {
            return false;
        }
        if p.get("maxLength")
            .and_then(Value::as_u64)
            .is_some_and(|m| m < VALUE_ROOM)
        {
            return false;
        }
    }
    true
}

/// A field's name that names a time or a date: `due_date`, `done_at`, `startedAt`, `end_time`,
/// `deadline`.
fn time_name(k: &str) -> bool {
    let low = k.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "date" | "time" | "due" | "deadline" | "timestamp"
    ) || [
        "_at",
        "-at",
        "_date",
        "-date",
        "_time",
        "-time",
        "timestamp",
        "deadline",
    ]
    .iter()
    .any(|s| low.ends_with(s))
        || ["At", "Date", "Time"].iter().any(|s| {
            k.strip_suffix(s)
                .is_some_and(|x| x.ends_with(|c: char| c.is_ascii_lowercase()))
        })
}

/// A field's name (lower case, letters and digits only) that names a time the server sets: the
/// moment an item was made, changed or removed.
fn server_time(n: &str) -> bool {
    if matches!(
        n,
        "datecreated"
            | "dateupdated"
            | "datemodified"
            | "datedeleted"
            | "lastmodified"
            | "lastupdated"
            | "lastchanged"
    ) {
        return true;
    }
    for w in [
        "created",
        "updated",
        "modified",
        "deleted",
        "inserted",
        "creation",
        "changed",
        "lastmodified",
        "lastupdated",
        "create",
        "update",
    ] {
        if let Some(rest) = n.strip_prefix(w) {
            let bare = matches!(
                w,
                "created"
                    | "updated"
                    | "modified"
                    | "deleted"
                    | "inserted"
                    | "changed"
                    | "lastmodified"
                    | "lastupdated"
            );
            if (rest.is_empty() && bare)
                || matches!(
                    rest,
                    "at" | "on" | "time" | "date" | "timestamp" | "ts" | "utc"
                )
            {
                return true;
            }
        }
    }
    false
}

fn json_body(spec: &Value, op: &Value) -> Option<Value> {
    let rb = resolve(spec, op.get("requestBody")?);
    let content = rb.get("content")?.as_object()?;
    let media = content
        .iter()
        .find(|(k, _)| k.contains("json"))
        .map(|(_, v)| v)?;
    Some(body_for(spec, media.get("schema")?, 0))
}

/// The id field of a create's answer: the 2xx answer's schema's `id`, or any `*id` field.
fn answer_id(spec: &Value, op: &Value) -> Option<String> {
    let rs = op.get("responses")?.as_object()?;
    for (code, r) in rs {
        if !code.starts_with('2') {
            continue;
        }
        let r = resolve(spec, r);
        let Some(content) = r.get("content").and_then(Value::as_object) else {
            continue;
        };
        for m in content.values() {
            let s = resolve(spec, m.get("schema").unwrap_or(&Value::Null));
            if let Some(p) = s.get("properties").and_then(Value::as_object) {
                if p.contains_key("id") {
                    return Some("id".into());
                }
                // Milestone 479 (tentative number): the item's own id (`ID`, `UID`, `uuid`)
                // before another's (`ParentUID`, `CoverUID`)
                for own in ["id", "uid", "uuid", "_id"] {
                    if let Some(k) = p.keys().find(|k| k.eq_ignore_ascii_case(own)) {
                        return Some(k.clone());
                    }
                }
                if let Some(k) = p.keys().find(|k| k.to_ascii_lowercase().ends_with("id")) {
                    return Some(k.clone());
                }
                // Milestone 503 (tentative number): the item inside a wrapper of the answer
                // (Planka's `{"item": {"id": ...}}`)
                for w in ["item", "data", "result", "object", "entity"] {
                    let inner = p.get(w).map(|x| resolve(spec, x));
                    let has_id = inner
                        .and_then(|x| x.get("properties"))
                        .and_then(Value::as_object)
                        .is_some_and(|o| o.contains_key("id"));
                    if has_id {
                        return Some(format!("{w}.id"));
                    }
                }
            }
        }
    }
    None
}

/// The schema of an operation's first 2xx JSON answer.
fn answer_schema<'a>(spec: &'a Value, op: &'a Value) -> Option<&'a Value> {
    let rs = op.get("responses")?.as_object()?;
    let mut codes: Vec<&String> = rs.keys().filter(|c| c.starts_with('2')).collect();
    codes.sort();
    codes.into_iter().find_map(|c| {
        let r = resolve(spec, &rs[c]);
        let content = r.get("content")?.as_object()?;
        let m = content
            .iter()
            .find(|(k, _)| k.contains("json"))
            .map(|(_, v)| v)?;
        Some(resolve(spec, m.get("schema")?))
    })
}

/// A schema's properties, resolved.
fn props_of<'a>(spec: &'a Value, schema: &'a Value) -> Vec<(&'a String, &'a Value)> {
    let mut o: Vec<(&String, &Value)> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|p| p.iter().map(|(k, v)| (k, resolve(spec, v))).collect())
        .unwrap_or_default();
    o.sort_by(|a, b| a.0.cmp(b.0));
    o
}

/// A count's name: an integer property such as `total`, `count`, `total_count` or `postCount`.
fn count_prop(spec: &Value, schema: &Value) -> Option<String> {
    props_of(spec, schema).into_iter().find_map(|(k, v)| {
        let n = k.to_ascii_lowercase().replace(['_', '-'], "");
        let int = matches!(
            v.get("type").and_then(Value::as_str),
            Some("integer" | "number")
        );
        (int && (n.contains("count") || n.starts_with("total") || n.starts_with("num")))
            .then(|| k.clone())
    })
}

/// Where a list's answer holds its elements: `.` for an array, else its first array property.
fn array_path(spec: &Value, schema: &Value) -> Option<String> {
    if schema.get("type").and_then(Value::as_str) == Some("array") {
        return Some(".".into());
    }
    props_of(spec, schema)
        .into_iter()
        .find(|(_, v)| v.get("type").and_then(Value::as_str) == Some("array"))
        .map(|(k, _)| k.clone())
}

/// Milestone 429: the lines that an OpenAPI description gives beside the write and the read of a
/// collection `col`: the collection's list, with its count when its answer has one.
/// Milestone 479 (tentative number): the query of a list's required parameters (PhotoPrism's
/// `GET /api/v1/albums` answers `400` without `count`): each one's default, example or first
/// value of its enumeration, else a number's maximum or 1000. None when a required parameter
/// has no such value (the plan then has no `list` line).
fn required_query(spec: &Value, op: &Value) -> Option<String> {
    let mut q: Vec<String> = Vec::new();
    for p in op
        .get("parameters")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let p = resolve(spec, p);
        if p["in"] != "query" || p["required"] != true {
            continue;
        }
        let name = p["name"].as_str()?;
        // Swagger 2.0 keeps the type on the parameter, OpenAPI 3 in its schema
        let sch = p.get("schema").map(|x| resolve(spec, x)).unwrap_or(p);
        let v = sch
            .get("default")
            .or_else(|| sch.get("example"))
            .or_else(|| sch.get("enum").and_then(|e| e.get(0)))
            .cloned()
            .or_else(|| match sch["type"].as_str() {
                Some("integer" | "number") => Some(
                    sch.get("maximum")
                        .and_then(Value::as_u64)
                        .map(|m| m.min(1000))
                        .unwrap_or(1000)
                        .into(),
                ),
                _ => None,
            })?;
        let v = match v {
            Value::String(x) => x,
            other => other.to_string(),
        };
        q.push(format!("{name}={}", form_value(&v)));
    }
    Some(q.join("&"))
}

fn openapi_ops(spec: &Value, base: &str, paths: &Map<String, Value>, col: &str) -> Vec<String> {
    let mut o = Vec::new();
    if let Some(get) = paths.get(col).and_then(|x| x.get("get")) {
        let Some(q) = required_query(spec, get) else {
            return o;
        };
        let q = if q.is_empty() { q } else { format!("?{q}") };
        o.push(format!("  list {base}{col}{q}"));
        if let Some(c) = answer_schema(spec, get).and_then(|s| count_prop(spec, s)) {
            o.push(format!("  count {c}"));
        }
    }
    o
}

/// The parent with counted children of an OpenAPI description: (parent's collection, the
/// parent's path `<col>/{x}`, the children's path `<col>/{x}/<sub>`, the count's name).
fn counted_children(
    spec: &Value,
    paths: &Map<String, Value>,
) -> Option<(String, String, String, String)> {
    let mut names: Vec<&String> = paths.keys().collect();
    names.sort();
    for p in names {
        let Some((parent, sub)) = p.rsplit_once('/') else {
            continue;
        };
        let Some((col, last)) = parent.rsplit_once('/') else {
            continue;
        };
        if sub.contains('{') || !last.starts_with('{') || col.contains('{') || col.is_empty() {
            continue;
        }
        let kids = &paths[p];
        let (Some(_), Some(_)) = (kids.get("post"), kids.get("get")) else {
            continue;
        };
        let Some(pget) = paths.get(parent).and_then(|x| x.get("get")) else {
            continue;
        };
        let Some(c) = answer_schema(spec, pget).and_then(|s| count_prop(spec, s)) else {
            continue;
        };
        if paths.get(col).and_then(|x| x.get("post")).is_none() {
            continue;
        }
        return Some((col.to_string(), parent.to_string(), p.clone(), c));
    }
    None
}

/// The resource of a parent with counted children (Milestone 429), from an OpenAPI description:
/// the parent made by `init`, the children as the items, the parent's PATCH, and its count.
fn openapi_counted(
    spec: &Value,
    base: &str,
    paths: &Map<String, Value>,
) -> Option<(Vec<String>, String)> {
    let (col, parent, kids, count) = counted_children(spec, paths)?;
    let pparam = parent.rsplit_once('/')?.1;
    let ppath = |t: &str| t.replace(pparam, "{parent}");
    let cpost = paths[&col].get("post")?;
    let pbody = json_body(spec, cpost).unwrap_or(Value::Object(Map::new()));
    let pid = answer_id(spec, cpost).unwrap_or_else(|| "id".into());
    let kpost = paths[&kids].get("post")?;
    let kbody = json_body(spec, kpost).unwrap_or(Value::Object(Map::new()));
    let kid = answer_id(spec, kpost).unwrap_or_else(|| "id".into());
    let mut o = vec![
        format!("  setup POST {base}{col} {pbody}"),
        format!("  keep parent {pid}"),
        format!("  write POST {base}{} {kbody}", ppath(&kids)),
        format!("  sid json {kid}"),
    ];
    // the read of a child by its id, else of the parent's list of children
    let kid_path = paths.keys().find(|k| {
        k.starts_with(&format!("{kids}/{{"))
            && k.matches('{').count() == 2
            && paths[*k].get("get").is_some()
    });
    let karray = answer_schema(spec, paths[&kids].get("get")?).and_then(|s| array_path(spec, s));
    match kid_path {
        Some(k) => {
            let (_, last) = k.rsplit_once('/')?;
            o.push(format!("  read {base}{}", ppath(k).replace(last, "{sid}")));
        }
        None => o.push(format!("  read {base}{}", ppath(&kids))),
    }
    o.push(format!("  list {base}{}", ppath(&kids)));
    if let Some(pp) = paths[&parent].get("patch") {
        // one string field of the PATCH's body takes the command's value
        let body = json_body(spec, pp).and_then(|b| {
            let (k, _) = b
                .as_object()?
                .iter()
                .find(|(_, v)| v.as_str() == Some("{v}"))?;
            Some(format!("{{\"{k}\":\"{{v}}\"}}"))
        });
        if let Some(b) = body {
            o.push(format!("  patch PATCH {base}{} {b}", ppath(&parent)));
        }
    }
    if let Some(a) = karray {
        o.push(format!("  aggregate {base}{} {count}", ppath(&parent)));
        o.push(format!("  children {base}{} {a}", ppath(&kids)));
    }
    Some((
        o,
        format!("the OpenAPI description's {parent} with its count {count} of {kids}, written while the parent changes"),
    ))
}

/// Milestone 437 (tentative number): whether the operation of a plan's first `setup` or `write`
/// line needs a credential by its OpenAPI description (its own `security:`, else the
/// description's), which hydo-drive does not have (Chatwoot's Platform API needs a token that
/// only a super administrator makes).
fn openapi_secured(spec: &Value, lines: &[String]) -> bool {
    let req = |v: Option<&Value>| {
        v.and_then(Value::as_array).is_some_and(|a| {
            a.iter()
                .any(|x| x.as_object().is_some_and(|o| !o.is_empty()))
        })
    };
    let Some((method, path)) = lines.iter().find_map(|l| {
        let t = l.trim_start();
        let r = t
            .strip_prefix("setup ")
            .or_else(|| t.strip_prefix("write "))?;
        let mut f = r.split_whitespace();
        Some((f.next()?.to_ascii_lowercase(), f.next()?.to_string()))
    }) else {
        return false;
    };
    let Some(paths) = spec.get("paths").and_then(Value::as_object) else {
        return false;
    };
    // the description's path that ends the plan's (the plan adds the servers' base)
    let op = paths
        .iter()
        .filter(|(k, _)| tail_matches(&path, k))
        .max_by_key(|(k, _)| k.len())
        .and_then(|(_, v)| v.get(&method));
    match op {
        Some(o) if o.get("security").is_some() => req(o.get("security")),
        Some(_) => req(spec.get("security")),
        None => false,
    }
}

/// Milestone 550 (tentative number): whether the operation of a plan's first `setup` or `write`
/// line documents a refusal for a caller without a sign-in (`401` or `403`), in a description
/// that has a sign-in operation but declares no security (Shiori's `POST /api/v1/tags` answers
/// `403`, and its `POST /api/v1/auth/login` signs in). Such a write gets the sign-in of an
/// account, as a write that its security marks does.
fn openapi_refuses_anonymous(spec: &Value, lines: &[String]) -> bool {
    let Some((method, path)) = lines.iter().find_map(|l| {
        let t = l.trim_start();
        let r = t
            .strip_prefix("setup ")
            .or_else(|| t.strip_prefix("write "))?;
        let mut f = r.split_whitespace();
        Some((f.next()?.to_ascii_lowercase(), f.next()?.to_string()))
    }) else {
        return false;
    };
    let Some(paths) = spec.get("paths").and_then(Value::as_object) else {
        return false;
    };
    let op = paths
        .iter()
        .filter(|(k, _)| tail_matches(&path, k))
        .max_by_key(|(k, _)| k.len())
        .and_then(|(_, v)| v.get(&method));
    op.and_then(|o| o.get("responses"))
        .and_then(Value::as_object)
        .is_some_and(|r| r.contains_key("401") || r.contains_key("403"))
        && login_op(spec, "u", "p").is_some()
}

/// Whether a plan's path ends with a description's path, part by part, where a `{x}` part of
/// the description matches any part (Milestone 493, tentative number: Vikunja's `/{username}/
/// avatar` matched every path that holds a `/` before, and hid the operation's security).
fn tail_matches(path: &str, key: &str) -> bool {
    let p: Vec<&str> = path.split('?').next().unwrap_or(path).split('/').collect();
    let k: Vec<&str> = key.trim_start_matches('/').split('/').collect();
    k.len() <= p.len()
        && p[p.len() - k.len()..]
            .iter()
            .zip(&k)
            .all(|(a, b)| a == b || (b.starts_with('{') && b.ends_with('}')))
}

/// Milestone 479 (tentative number): a Swagger 2.0 description in the shape of OpenAPI 3, as
/// far as the plan reads it: `basePath` as the first server, an operation's `in: body`
/// parameter as its `requestBody`, an answer's `schema` as its JSON content, and
/// `securityDefinitions` as `components.securitySchemes`. An OpenAPI 3 description is returned
/// as it is.
pub fn as_openapi3(mut spec: Value) -> Value {
    if spec.get("swagger").is_none() || spec.get("openapi").is_some() {
        return spec;
    }
    if let Some(b) = spec
        .get("basePath")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        spec["servers"] = serde_json::json!([{ "url": b }]);
    }
    if let Some(d) = spec.get("securityDefinitions").cloned() {
        spec["components"]["securitySchemes"] = d;
    }
    if let Some(paths) = spec.get_mut("paths").and_then(Value::as_object_mut) {
        for ops in paths.values_mut() {
            let Some(ops) = ops.as_object_mut() else {
                continue;
            };
            for op in ops.values_mut() {
                let Some(o) = op.as_object_mut() else {
                    continue;
                };
                let body = o
                    .get("parameters")
                    .and_then(Value::as_array)
                    .and_then(|a| a.iter().find(|x| x["in"] == "body"))
                    .and_then(|x| x.get("schema"))
                    .cloned();
                if let Some(schema) = body {
                    o.insert(
                        "requestBody".into(),
                        serde_json::json!({"content": {"application/json": {"schema": schema}}}),
                    );
                }
                if let Some(rs) = o.get_mut("responses").and_then(Value::as_object_mut) {
                    for r in rs.values_mut() {
                        if let Some(schema) = r.get("schema").cloned() {
                            r["content"] =
                                serde_json::json!({"application/json": {"schema": schema}});
                        }
                    }
                }
            }
        }
    }
    spec
}

/// The path part of an OpenAPI description's first server (`https://api.x/v1` gives `/v1`).
fn spec_base(spec: &Value) -> String {
    spec.get("servers")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.get("url"))
        .and_then(Value::as_str)
        .map(|u| {
            let p = u
                .split("://")
                .nth(1)
                .map(|r| r.find('/').map(|k| &r[k..]).unwrap_or(""))
                .unwrap_or(u);
            p.trim_end_matches('/').to_string()
        })
        .unwrap_or_default()
}

/// The words of a variable that name another service's account, not the app's: a database,
/// a mail server, a broker ([`named_signin`], [`env_auth`]).
const NAMED_OTHER: &[&str] = &[
    "DB",
    "DATABASE",
    "POSTGRES",
    "POSTGRESQL",
    "PG",
    "MYSQL",
    "MARIADB",
    "MONGO",
    "MONGODB",
    "REDIS",
    "SMTP",
    "MAIL",
    "EMAIL",
    "S3",
    "MINIO",
    "RABBITMQ",
    "AMQP",
    "LDAP",
    "KEYSTORE",
    "TRUSTSTORE",
    "SSL",
    "TLS",
    "CERT",
    "PROXY",
    "ELASTIC",
    "ELASTICSEARCH",
    "CLICKHOUSE",
    "NATS",
    "KAFKA",
    "MQTT",
    "SQL",
    "CACHE",
    "QUEUE",
    "BROKER",
    "SFTP",
    "FTP",
    "IMAP",
    "SMB",
    "VNC",
    "REGISTRY",
    "DOCKER",
    "GIT",
    "MEILI",
    "TYPESENSE",
    "OPENSEARCH",
    "VALKEY",
];

/// Milestone 479 (tentative number): the user and the password of an account that a service's
/// environment names, and the names of the variables: `<P>_PASSWORD` (or `_PASS`, `_PASSWD`,
/// `_PWD`) with `<P>_USER` (or `_USERNAME`, `_NAME`, `_LOGIN`, `_EMAIL`), where `<P>` names an
/// administrator or a first user (`ADMIN`, `SUPERUSER`, `DEFAULTUSER`, `OWNER`, `INITIAL`) and
/// no other service's account (a database's, a mail server's). An administrator without a user
/// variable is `admin`, the default of most apps (Gotify's `GOTIFY_DEFAULTUSER_PASS`). A pair of
/// `<P>_USERNAME` and `<P>_PASSWORD` counts without such a word, after the administrators.
pub fn named_signin(s: &Svc) -> Option<(String, String, String)> {
    const PASS: &[&str] = &["_PASSWORD", "_PASSWD", "_PASS", "_PWD"];
    const USER: &[&str] = &[
        "_USERNAME",
        "_USER_NAME",
        "_USER",
        "_LOGIN",
        "_EMAIL",
        "_MAIL",
        "_NAME",
    ];
    const ACCOUNT: &[&str] = &[
        "ADMIN",
        "ADMINISTRATOR",
        "SUPERUSER",
        "DEFAULTUSER",
        "OWNER",
        "INITIAL",
        "DEFAULT",
        "FIRST",
        "SUPERADMIN",
        "ROOTUSER",
    ];
    const OTHER: &[&str] = NAMED_OTHER;
    let get = |k: &str| {
        s.env
            .iter()
            .find(|(x, v)| x == k && !v.is_empty())
            .map(|(_, v)| v.clone())
    };
    let mut best: Option<(u8, String, String, String)> = None;
    for (k, pw) in &s.env {
        let Some(pre) = PASS.iter().find_map(|x| k.strip_suffix(x)) else {
            continue;
        };
        if pw.is_empty() || pre.is_empty() {
            continue;
        }
        let words: Vec<&str> = pre.split('_').collect();
        if words.iter().any(|w| OTHER.contains(w)) {
            continue;
        }
        let account = words.iter().any(|w| ACCOUNT.contains(w));
        let user = USER
            .iter()
            .map(|x| format!("{pre}{x}"))
            .find_map(|uk| get(&uk).map(|u| (uk, u)));
        let (rank, u, names) = match (account, user) {
            (true, Some((uk, u))) => (2, u, format!("{uk} and {k}")),
            (true, None) => (1, "admin".to_string(), format!("{k}, with the user admin")),
            (false, Some((uk, u))) if uk.ends_with("_USERNAME") => (0, u, format!("{uk} and {k}")),
            _ => continue,
        };
        if best.as_ref().is_none_or(|b| rank > b.0) {
            best = Some((rank, u, pw.clone(), names));
        }
    }
    best.map(|(_, u, p, n)| (u, p, n))
}

/// The property names of a sign-in's body that take the user and the password.
fn is_user_field(k: &str) -> bool {
    let n = k.to_ascii_lowercase().replace(['_', '-'], "");
    matches!(
        n.as_str(),
        "username"
            | "user"
            | "login"
            | "loginid"
            | "email"
            | "identifier"
            | "emailorusername"
            | "account"
            | "name"
            | "usernameoremail"
            | "emailorldaploginid"
    )
}

fn is_password_field(k: &str) -> bool {
    let n = k.to_ascii_lowercase().replace(['_', '-'], "");
    matches!(n.as_str(), "password" | "pass" | "passwd" | "pwd")
}

/// The token's field in a sign-in's answer: one of the usual names, at the top or under `data`,
/// else `access_token`, OAuth's name.
fn token_field(spec: &Value, op: &Value) -> String {
    const NAMES: &[&str] = &[
        "access_token",
        "accessToken",
        "token",
        "jwt",
        "id_token",
        "auth_token",
        "authToken",
        "session_token",
        "sessionToken",
    ];
    let Some(sch) = answer_schema(spec, op) else {
        return "access_token".into();
    };
    for (pre, s) in [
        ("", sch),
        ("data.", resolve(spec, &sch["properties"]["data"])),
    ] {
        if let Some(p) = s.get("properties").and_then(Value::as_object) {
            if let Some(n) = NAMES.iter().find(|n| p.contains_key(**n)) {
                return format!("{pre}{n}");
            }
        }
    }
    // Milestone 503 (tentative number): a text field that the description calls a token
    // (Planka's answer `{"item": "<token>"}`, "Access token for API authentication")
    if let Some(p) = sch.get("properties").and_then(Value::as_object) {
        if let Some((k, _)) = p.iter().find(|(_, v)| {
            let v = resolve(spec, v);
            v["type"] == "string"
                && v.get("description")
                    .and_then(Value::as_str)
                    .is_some_and(|d| d.to_ascii_lowercase().contains("token"))
        }) {
            return k.clone();
        }
    }
    "access_token".into()
}

/// Milestone 479 (tentative number): the sign-in operation of an OpenAPI description: a POST
/// whose last part is `login`, `session`, `sessions`, `signin`, `sign-in`, `authenticate` or
/// `auth` (not OAuth's, OpenID's or SAML's), whose body has a password, or no schema. Its
/// path, its JSON body with the user and the password, and the token's field.
fn login_op(spec: &Value, user: &str, pw: &str) -> Option<(String, String, String)> {
    const LAST: &[&str] = &[
        "login",
        "signin",
        "sign-in",
        "sign_in",
        "session",
        "sessions",
        "authenticate",
        "auth",
    ];
    let paths = spec.get("paths")?.as_object()?;
    let mut cands: Vec<(usize, &String, &Value)> = paths
        .iter()
        .filter_map(|(p, ops)| {
            let low = p.to_ascii_lowercase();
            if [
                "oauth", "oidc", "saml", "logout", "2fa", "otp", "sso", "token",
            ]
            .iter()
            .any(|w| low.contains(w))
            {
                return None;
            }
            let last = low.trim_end_matches('/').rsplit('/').next()?;
            let rank = LAST.iter().position(|x| *x == last)?;
            Some((rank, p, ops.get("post")?))
        })
        .collect();
    // Milestone 503 (tentative number): an operation whose summary or id says that it signs
    // in, after those (Planka's `POST /access-tokens`, "User login", `createAccessToken`)
    for (p, ops) in paths {
        let Some(op) = ops.get("post") else {
            continue;
        };
        let text = format!(
            "{} {}",
            op.get("summary").and_then(Value::as_str).unwrap_or(""),
            op.get("operationId").and_then(Value::as_str).unwrap_or("")
        )
        .to_ascii_lowercase()
        .replace(['-', '_'], " ");
        let says = ["login", "log in", "sign in", "signin", "authenticate"]
            .iter()
            .any(|w| text.contains(w));
        let low = p.to_ascii_lowercase();
        let other = ["oauth", "oidc", "saml", "logout", "2fa", "otp", "sso", "{"]
            .iter()
            .any(|w| low.contains(w))
            || ["oidc", "sso", "saml", "oauth", "logout", "totp", "2fa"]
                .iter()
                .any(|w| text.contains(w));
        if says && !other && !cands.iter().any(|(_, q, _)| *q == p) {
            cands.push((LAST.len(), p, op));
        }
    }
    cands.sort_by_key(|(r, p, _)| (*r, p.len()));
    cands.into_iter().find_map(|(_, p, op)| {
        // a sign-in by a form (Gotify's `/auth/local/login` takes basic authentication and a
        // form) is not this JSON one
        let form = op
            .get("consumes")
            .and_then(Value::as_array)
            .is_some_and(|c| {
                !c.iter()
                    .any(|x| x.as_str().is_some_and(|x| x.contains("json")))
            })
            || op
                .get("parameters")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|x| x["in"] == "formData"))
            || op
                .get("requestBody")
                .and_then(|rb| resolve(spec, rb).get("content"))
                .and_then(Value::as_object)
                .is_some_and(|c| !c.keys().any(|k| k.contains("json")));
        if form {
            return None;
        }
        let schema = op
            .get("requestBody")
            .map(|rb| resolve(spec, rb))
            .and_then(|rb| {
                rb.get("content")?
                    .as_object()?
                    .iter()
                    .find(|(k, _)| k.contains("json"))
                    .map(|(_, v)| v)
            })
            .and_then(|m| m.get("schema"))
            .map(|s| resolve(spec, s));
        let props: Vec<String> = schema
            .and_then(|s| s.get("properties"))
            .and_then(Value::as_object)
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        let mut body = Map::new();
        if props.is_empty() {
            body.insert("username".into(), user.into());
            if user.contains('@') {
                body.insert("email".into(), user.into());
            }
            body.insert("password".into(), pw.into());
        } else {
            let pass = props.iter().find(|k| is_password_field(k))?;
            // the user's name in one field: `username` before `email` unless the user is an
            // address
            let users: Vec<&String> = props.iter().filter(|k| is_user_field(k)).collect();
            let field = users
                .iter()
                .find(|k| (k.to_ascii_lowercase().contains("mail")) == user.contains('@'))
                .or(users.first())?;
            body.insert((*field).clone(), user.into());
            body.insert(pass.clone(), pw.into());
        }
        Some((
            format!("{}{p}", spec_base(spec)),
            Value::Object(body).to_string(),
            token_field(spec, op),
        ))
    })
}

/// Milestone 503 (tentative number): the step that a sign-in asks for before it gives a session:
/// a `POST` under the sign-in's path that takes a pending token (a required field whose name
/// says `pending`, which the sign-in's refusal carries) and other required fields that `GET`
/// operations without a required parameter answer, at the top or in a wrapper (`item`, `data`).
/// Planka's `POST /api/access-tokens` answers 403 with `pendingToken` until the user accepts its
/// terms by `POST /api/access-tokens/accept-terms` with the `signature` of `GET /api/terms`. A
/// step that ends the flow (`revoke`, `cancel`) is no such step, and one whose field no `GET`
/// gives (a TOTP code) is left out. The plan's lines before the `login` line, and how.
fn pending_steps(spec: &Value, login: &str, body: &str) -> Option<(Vec<String>, String)> {
    let paths = spec.get("paths")?.as_object()?;
    let base = spec_base(spec);
    let rel = login
        .strip_prefix(&base)
        .unwrap_or(login)
        .trim_end_matches('/');
    let flat = |k: &str| -> String {
        k.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase()
    };
    // the GETs that answer a field: (path, the field's path in the answer)
    let source = |field: &str| -> Option<(String, String)> {
        let mut names: Vec<&String> = paths.keys().collect();
        names.sort();
        names.into_iter().find_map(|p| {
            let op = paths[p].get("get")?;
            if p.contains('{')
                || op
                    .get("parameters")
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.iter().any(|x| resolve(spec, x)["required"] == true))
            {
                return None;
            }
            let sch = answer_schema(spec, op)?;
            let props = props_of(spec, sch);
            if let Some((k, _)) = props.iter().find(|(k, _)| flat(k) == flat(field)) {
                return Some((p.clone(), (*k).clone()));
            }
            props.into_iter().find_map(|(w, v)| {
                let inner = props_of(spec, resolve(spec, v));
                inner
                    .into_iter()
                    .find(|(k, _)| flat(k) == flat(field))
                    .map(|(k, _)| (p.clone(), format!("{w}.{k}")))
            })
        })
    };
    let var = |k: &str| -> String {
        let v = flat(k);
        if matches!(v.as_str(), "id" | "v" | "sid" | "ref" | "jid") {
            format!("step{v}")
        } else {
            v
        }
    };
    let mut best: Option<(usize, Vec<String>, String)> = None;
    for (p, ops) in paths {
        let Some(sub) = p.trim_end_matches('/').strip_prefix(&format!("{rel}/")) else {
            continue;
        };
        if sub.contains('/') || sub.contains('{') {
            continue;
        }
        let low = sub.to_ascii_lowercase();
        if [
            "revoke", "cancel", "delete", "logout", "reject", "refresh", "resend",
        ]
        .iter()
        .any(|w| low.contains(w))
        {
            continue;
        }
        let Some(op) = ops.get("post") else {
            continue;
        };
        let fields = op_fields(spec, op);
        let req: Vec<&crate::bodyscan::Field> = fields.iter().filter(|f| f.required).collect();
        let Some(pending) = req
            .iter()
            .find(|f| f.name.to_ascii_lowercase().contains("pending"))
        else {
            continue;
        };
        let mut gets = Vec::new();
        let mut step = Map::new();
        let mut ok = true;
        for f in &req {
            let v = var(&f.name);
            step.insert(f.name.clone(), Value::from(format!("{{{v}}}")));
            if f.name == pending.name {
                continue;
            }
            match source(&f.name) {
                Some((gp, at)) => {
                    gets.push(format!("  firstuser GET {base}{gp}"));
                    gets.push(format!("  keep {v} {at}"));
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || best.as_ref().is_some_and(|b| b.0 >= req.len()) {
            continue;
        }
        let mut lines = vec![
            format!("  firstuser POST {login} {body}"),
            format!("  keep {} {}", var(&pending.name), pending.name),
        ];
        lines.extend(gets);
        lines.push(format!(
            "  firstuser POST {base}{p} {}",
            Value::Object(step)
        ));
        best = Some((
            req.len(),
            lines,
            format!(
                "after the step POST {base}{p}, which takes the {} that the sign-in's refusal carries",
                pending.name
            ),
        ));
    }
    best.map(|(_, l, h)| (l, h))
}

/// The names of an OpenAPI description's basic authentication schemes (`type: basic` in
/// Swagger 2.0, `scheme: basic` of `type: http` in OpenAPI 3).
fn basic_schemes(spec: &Value) -> Vec<String> {
    spec.pointer("/components/securitySchemes")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(_, v)| {
                    v["type"] == "basic"
                        || (v["type"] == "http"
                            && v["scheme"]
                                .as_str()
                                .is_some_and(|x| x.eq_ignore_ascii_case("basic")))
                })
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a `security` list (of an operation, or the description's own) names one of `names`.
fn security_names(sec: &Value, names: &[String]) -> bool {
    sec.as_array().is_some_and(|a| {
        a.iter().any(|r| {
            r.as_object()
                .is_some_and(|o| o.keys().any(|k| names.contains(k)))
        })
    })
}

/// Whether an OpenAPI description declares basic authentication for its operations: a basic
/// scheme, and the description's own `security` names it or there is none. Milestone 550
/// (tentative number): SFTPGo declares basic authentication only for `GET /api/v2/token`, and
/// its `security` asks every other operation for a bearer token or an API key; the plan sent
/// basic authentication with every write, and each was refused ("no token found").
fn declares_basic(spec: &Value) -> bool {
    let names = basic_schemes(spec);
    !names.is_empty()
        && spec
            .get("security")
            .is_none_or(|sec| security_names(sec, &names))
}

/// Milestone 550 (tentative number): an operation that signs in by basic authentication and
/// answers a token, which the description's other operations take: its own `security` names a
/// basic scheme, the description's does not, and its answer has a token field (SFTPGo's `GET
/// /api/v2/token` answers `access_token`). Its method, its path and the token's field.
fn basic_token_op(spec: &Value) -> Option<(String, String, String)> {
    let names = basic_schemes(spec);
    if names.is_empty() || declares_basic(spec) {
        return None;
    }
    let paths = spec.get("paths")?.as_object()?;
    let mut found: Vec<(usize, String, String, String)> = Vec::new();
    for (p, ops) in paths {
        if p.contains('{') {
            continue;
        }
        let low = p.to_ascii_lowercase();
        if ["logout", "refresh", "revoke", "oauth", "oidc", "2fa", "otp"]
            .iter()
            .any(|w| low.contains(w))
        {
            continue;
        }
        for m in ["get", "post"] {
            let Some(op) = ops.get(m) else {
                continue;
            };
            if !op
                .get("security")
                .is_some_and(|sec| security_names(sec, &names))
            {
                continue;
            }
            // a required parameter or body that the sign-in cannot fill is another operation
            let required = op
                .get("parameters")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|x| resolve(spec, x)["required"] == true))
                || op
                    .get("requestBody")
                    .is_some_and(|b| resolve(spec, b)["required"] == true);
            if required {
                continue;
            }
            let Some(sch) = answer_schema(spec, op) else {
                continue;
            };
            let field = token_field(spec, op);
            let has = |s: &Value, f: &str| {
                f.split('.')
                    .try_fold(s, |s, k| {
                        resolve(spec, s).get("properties").and_then(|p| p.get(k))
                    })
                    .is_some()
            };
            if !has(sch, &field) {
                continue;
            }
            let last = low.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            let rank = usize::from(!last.contains("token"));
            found.push((
                rank,
                m.to_ascii_uppercase(),
                format!("{}{p}", spec_base(spec)),
                field,
            ));
        }
    }
    found.sort();
    found.into_iter().next().map(|(_, m, p, f)| (m, p, f))
}

/// Milestone 479 (tentative number): the plan's lines that sign in as `user` with `pw`, how,
/// and whether a description says so (else they are a guess): the description's sign-in
/// operation, basic authentication that it declares, a sign-in route of the scan with a guessed
/// body, or basic authentication.
fn signin_lines(
    spec: Option<&Value>,
    writes: Option<&crate::writescan::Writes>,
    user: &str,
    pw: &str,
) -> (Vec<String>, String, bool) {
    let basic = format!(
        "  header Authorization: Basic {}",
        crate::htmlreport::base64(format!("{user}:{pw}").as_bytes())
    );
    if let Some(spec) = spec {
        if let Some((path, body, token)) = login_op(spec, user, pw) {
            // Milestone 503 (tentative number): a step that the sign-in asks for first, with a
            // pending token (Planka's acceptance of its terms)
            let (mut lines, how) = match pending_steps(spec, &path, &body) {
                Some((l, h)) => (l, format!(", {h}")),
                None => (Vec::new(), String::new()),
            };
            lines.push(format!("  login POST {path} {body}"));
            lines.push(format!("  token json {token}"));
            return (
                lines,
                format!("through the description's POST {path}{how}"),
                true,
            );
        }
        // Milestone 550 (tentative number): basic authentication for a token, then the token
        if let Some((m, path, token)) = basic_token_op(spec) {
            return (
                vec![
                    basic,
                    format!("  login {m} {path}"),
                    format!("  token json {token}"),
                ],
                format!(
                    "through the description's {m} {path}, which takes basic authentication and \
                     answers the token that its other operations take"
                ),
                true,
            );
        }
        if declares_basic(spec) {
            return (
                vec![basic],
                "by basic authentication, which the description declares".into(),
                true,
            );
        }
    }
    let route = writes.and_then(|w| {
        w.routes.iter().find(|r| {
            let last = r
                .path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("");
            r.method == "POST"
                && r.class == "session"
                && !r.path.contains('{')
                && matches!(
                    last.to_ascii_lowercase().as_str(),
                    "login" | "signin" | "sign-in" | "session" | "sessions" | "authenticate"
                )
        })
    });
    if let Some(r) = route {
        let mut body = Map::new();
        body.insert(
            if user.contains('@') {
                "email"
            } else {
                "username"
            }
            .into(),
            user.into(),
        );
        body.insert("password".into(), pw.into());
        return (
            vec![
                format!("  login POST {} {}", r.path, Value::Object(body)),
                "  token json access_token".into(),
            ],
            format!(
                "through the sign-in route POST {} ({}:{}), with a guessed body and token",
                r.path, r.file, r.line
            ),
            false,
        );
    }
    (
        vec![basic],
        "by basic authentication, a guess: no sign-in route was found".into(),
        false,
    )
}

/// Milestone 552 (tentative number): the credentials that a service's Compose environment gives
/// its own API, and the kind of authentication that it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvAuth {
    /// Basic authentication: the user, the password, and the names of their variables.
    Basic {
        user: String,
        pw: String,
        names: String,
    },
    /// A token or an API key: its value and the name of its variable.
    Token { value: String, name: String },
}

/// The words of a variable that name another program's credentials, not the app's own API.
const FOREIGN_TOKEN: &[&str] = &[
    "GITHUB",
    "GITLAB",
    "GITEA",
    "SLACK",
    "TELEGRAM",
    "DISCORD",
    "CLOUDFLARE",
    "OPENAI",
    "ANTHROPIC",
    "SENTRY",
    "STRIPE",
    "AWS",
    "GOOGLE",
    "GCP",
    "AZURE",
    "TWILIO",
    "SENDGRID",
    "MAILGUN",
    "POSTMARK",
    "NPM",
    "HUGGINGFACE",
    "HF",
    "MAPBOX",
    "OAUTH",
    "OIDC",
    "REFRESH",
    "CSRF",
    "BOT",
    "WEBHOOK",
    "VAPID",
    "PUSH",
    "UPSTREAM",
    "REMOTE",
    "LICENSE",
];

/// Milestone 552 (tentative number): how a service's Compose environment says that its API takes
/// credentials. Dagu's documented Compose setup sets `DAGU_AUTH_MODE=basic` with
/// `DAGU_AUTH_BASIC_USERNAME` and `DAGU_AUTH_BASIC_PASSWORD`, and its OpenAPI description's
/// `POST /api/v1/auth/login` then answers 401 "Authentication is not enabled" (bug campaign Y).
///
/// - A variable of the mode (`*_AUTH_MODE`, `*_AUTH_TYPE`, `*_AUTH_METHOD`) decides: `basic`
///   takes the pair of a user and a password, `token`, `bearer` or `api_key` takes a token, and
///   any other value (a built-in sign-in, OIDC, none) leaves the sign-in to the description.
/// - Without one, a pair whose names say `BASIC` (`<P>_BASIC_USERNAME` and
///   `<P>_BASIC_PASSWORD`, `BASIC_AUTH_USER` and `BASIC_AUTH_PASSWORD`) is basic
///   authentication, else a variable of the app's own token (`*_TOKEN`, `*_API_KEY`,
///   `*_APIKEY` whose name says `AUTH` or `API`, and no other program or service) is a token.
pub fn env_auth(s: &Svc) -> Option<EnvAuth> {
    const PASS: &[&str] = &["_PASSWORD", "_PASSWD", "_PASS", "_PWD"];
    const USER: &[&str] = &["_USERNAME", "_USER_NAME", "_USER", "_LOGIN", "_NAME"];
    let get = |k: &str| {
        s.env
            .iter()
            .find(|(x, v)| x == k && !v.is_empty())
            .map(|(_, v)| v.clone())
    };
    let words = |k: &str| -> Vec<String> { k.split('_').map(str::to_string).collect() };
    let placeholder = |v: &str| v.contains("${") || v.starts_with('<') || v.trim().is_empty();
    let mode = s.env.iter().find_map(|(k, v)| {
        ["_AUTH_MODE", "_AUTH_TYPE", "_AUTH_METHOD"]
            .iter()
            .any(|x| k.ends_with(x) || k == &x[1..])
            .then(|| v.trim().to_ascii_lowercase())
    });
    let basic_pair = s.env.iter().find_map(|(k, pw)| {
        let pre = PASS.iter().find_map(|x| k.strip_suffix(x))?;
        if pw.is_empty() || placeholder(pw) || !words(pre).iter().any(|w| w == "BASIC") {
            return None;
        }
        USER.iter().find_map(|x| {
            let uk = format!("{pre}{x}");
            get(&uk)
                .filter(|u| !placeholder(u))
                .map(|u| EnvAuth::Basic {
                    user: u,
                    pw: pw.clone(),
                    names: format!("{uk} and {k}"),
                })
        })
    });
    let token = s.env.iter().find_map(|(k, v)| {
        let own = [
            "_TOKEN",
            "_API_KEY",
            "_APIKEY",
            "_API_TOKEN",
            "_ACCESS_TOKEN",
        ]
        .iter()
        .any(|x| k.ends_with(x))
            || matches!(
                k.as_str(),
                "API_KEY" | "APIKEY" | "API_TOKEN" | "AUTH_TOKEN"
            );
        let w = words(k);
        let app = w.iter().any(|x| x == "AUTH" || x == "API" || x == "APIKEY");
        let other = w.iter().any(|x| {
            FOREIGN_TOKEN.contains(&x.as_str())
                || x == "SECRET"
                || x == "JWT"
                || named_other_service(x)
        });
        (own && app && !other && !v.is_empty() && !placeholder(v)).then(|| EnvAuth::Token {
            value: v.clone(),
            name: k.clone(),
        })
    });
    match mode.as_deref() {
        Some("basic") => basic_pair.or_else(|| {
            named_signin(s).map(|(user, pw, names)| EnvAuth::Basic { user, pw, names })
        }),
        Some("token" | "bearer" | "api_key" | "apikey" | "api-key" | "key") => token,
        Some(_) => None,
        None => basic_pair.or(token),
    }
}

/// Whether a word of a variable's name names another service's account ([`named_signin`]'s
/// list: a database, a mail server, a broker).
fn named_other_service(w: &str) -> bool {
    NAMED_OTHER.contains(&w)
}

/// The header of an API key that an OpenAPI description declares (`type: apiKey`, `in:
/// header`), if any.
fn api_key_header(spec: &Value) -> Option<String> {
    spec.pointer("/components/securitySchemes")
        .and_then(Value::as_object)?
        .values()
        .find_map(|v| {
            (v["type"] == "apiKey" && v["in"] == "header")
                .then(|| v["name"].as_str().map(str::to_string))
                .flatten()
        })
}

/// Whether an OpenAPI description declares a bearer token (`scheme: bearer` of `type: http`).
fn declares_bearer(spec: &Value) -> bool {
    spec.pointer("/components/securitySchemes")
        .and_then(Value::as_object)
        .is_some_and(|m| {
            m.values().any(|v| {
                v["type"] == "http"
                    && v["scheme"]
                        .as_str()
                        .is_some_and(|x| x.eq_ignore_ascii_case("bearer"))
            })
        })
}

/// Milestone 552 (tentative number): the plan's line that sends the credentials of
/// [`env_auth`], how, and whether the description agrees (else the line is a guess): basic
/// authentication always, since the Compose file names its mode or its variables say `BASIC`;
/// a token as the API key's header that the description declares, else as a bearer token.
fn env_auth_lines(a: &EnvAuth, spec: Option<&Value>) -> (String, String, bool) {
    match a {
        EnvAuth::Basic { user, pw, names } => (
            format!(
                "  header Authorization: Basic {}",
                crate::htmlreport::base64(format!("{user}:{pw}").as_bytes())
            ),
            format!("by basic authentication as the user that the Compose file sets ({names})"),
            true,
        ),
        EnvAuth::Token { value, name } => match spec.and_then(api_key_header) {
            Some(h) => (
                format!("  header {h}: {value}"),
                format!(
                    "with the API key that the Compose file sets ({name}), in the header {h} that the description declares"
                ),
                true,
            ),
            None => (
                format!("  header Authorization: Bearer {value}"),
                format!("with the token that the Compose file sets ({name}), as a bearer token"),
                spec.is_some_and(declares_bearer),
            ),
        },
    }
}

/// Milestone 552 (tentative number): whether an app's answer says that a way of signing in is
/// off (Dagu's `POST /api/v1/auth/login` answers 401 "Authentication is not enabled" when its
/// Compose setup takes basic authentication). Only the part after `answered` counts, the app's
/// own words.
fn signin_off(why: &str) -> bool {
    let answer = why
        .split_once(" answered ")
        .map_or(why, |(_, a)| a)
        .to_ascii_lowercase();
    let off = [
        "not enabled",
        "disabled",
        "is off",
        "turned off",
        "not configured",
    ]
    .iter()
    .any(|w| answer.contains(w));
    let auth = [
        "auth",
        "login",
        "log in",
        "sign in",
        "sign-in",
        "signin",
        "password",
        "credential",
        "basic",
    ]
    .iter()
    .any(|w| answer.contains(w));
    off && auth
}

/// Milestone 552 (tentative number): resource `id` of the plan signed in another way, when the
/// app answered that the way of the plan is off ([`signin_off`]): a `login` step gives way to
/// basic authentication with the credentials that the Compose file names ([`env_auth`], else
/// [`named_signin`]), and basic authentication gives way to the description's sign-in
/// ([`login_op`]) with the same credentials. The new plan and what changed; `None` when the
/// answer does not say so or there is no other way.
pub fn switch_signin(
    plan: &str,
    id: &str,
    why: &str,
    manifest: &str,
    top: &Path,
) -> Option<(String, String)> {
    if !signin_off(why) {
        return None;
    }
    let lines: Vec<&str> = plan.lines().collect();
    let head = format!("resource {id} ");
    let start = lines.iter().position(|l| l.starts_with(&head))?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| !(l.starts_with(' ') || l.starts_with('\t')))
        .map_or(lines.len(), |k| start + 1 + k);
    let block = &lines[start + 1..end];
    let name = block
        .iter()
        .find_map(|l| l.trim().strip_prefix("service "))?
        .trim()
        .to_string();
    let svc = services(manifest)
        .ok()?
        .into_iter()
        .find(|s| s.name == name)?;
    let creds = match env_auth(&svc) {
        Some(EnvAuth::Basic { user, pw, names }) => Some((user, pw, names)),
        _ => named_signin(&svc),
    }?;
    let is_login = |l: &str| {
        let t = l.trim_start();
        t.starts_with("login ") || t.starts_with("token ")
    };
    let is_basic = |l: &str| l.trim_start().starts_with("header Authorization: Basic ");
    let answer = why.to_ascii_lowercase();
    let (new_lines, what): (Vec<String>, String) = if block
        .iter()
        .any(|l| l.trim_start().starts_with("login "))
    {
        let a = EnvAuth::Basic {
            user: creds.0.clone(),
            pw: creds.1.clone(),
            names: creds.2.clone(),
        };
        let (line, how, _) = env_auth_lines(&a, None);
        let mut v = vec![line];
        v.extend(
            block
                .iter()
                .filter(|l| !is_login(l) && !is_basic(l))
                .map(|l| l.to_string()),
        );
        (
            v,
            format!("the app's sign-in route is off, so the resource signs in {how}"),
        )
    } else if block.iter().any(|l| is_basic(l)) && answer.contains("basic") {
        let spec = openapi_files(top).into_iter().find_map(|p| {
            let t = std::fs::read_to_string(&p).ok()?;
            let spec = as_openapi3(hydo_compose::openapi::load_spec(&t).ok()?);
            login_op(&spec, &creds.0, &creds.1).map(|l| (l, p))
        });
        let ((path, body, token), p) = spec?;
        let mut v = vec![
            format!("  login POST {path} {body}"),
            format!("  token json {token}"),
        ];
        v.extend(block.iter().filter(|l| !is_basic(l)).map(|l| l.to_string()));
        (
                v,
                format!(
                    "the app's basic authentication is off, so the resource signs in through the description's POST {path} ({}) as the user that the Compose file names ({})",
                    p.strip_prefix(top).unwrap_or(&p).display(),
                    creds.2
                ),
            )
    } else {
        return None;
    };
    // the `service` line stays first, as the generator writes it
    let mut body: Vec<String> = Vec::new();
    let (svc_lines, rest): (Vec<String>, Vec<String>) = new_lines
        .into_iter()
        .partition(|l| l.trim_start().starts_with("service "));
    body.extend(svc_lines);
    body.extend(rest);
    let mut out: Vec<String> = lines[..=start].iter().map(|l| l.to_string()).collect();
    out.extend(body);
    out.extend(lines[end..].iter().map(|l| l.to_string()));
    let mut t = out.join("\n");
    t.push('\n');
    Some((t, what))
}

/// Milestone 493 (tentative number): the last words of a request that makes an app's first
/// user: a setup wizard's, an installation's or a sign-up's.
const SETUP_WORDS: &[&str] = &[
    "setup",
    "set-up",
    "register",
    "signup",
    "sign-up",
    "sign_up",
    "install",
    "init",
    "initialize",
    "initialise",
    "onboard",
    "onboarding",
    "bootstrap",
    "first-user",
    "create-admin",
];

/// Words of a path whose setup or sign-up is not the app's first user: another service's
/// sign-in, a second factor, a password's reset, a webhook.
const NOT_FIRST_USER: &[&str] = &[
    "oauth",
    "oidc",
    "saml",
    "sso",
    "2fa",
    "mfa",
    "otp",
    "totp",
    "webauthn",
    "passkey",
    "password",
    "token",
    "webhook",
    "webhooks",
    "integration",
    "integrations",
    "plugin",
    "plugins",
    "device",
    "devices",
];

/// Milestone 550 (tentative number): the last words of a setup wizard's step that finishes it,
/// under a part of the path that names the setup (SilverBullet's `POST /.setup/api/complete`).
const FINISH_WORDS: &[&str] = &["complete", "finish", "finalize", "finalise", "done"];

/// Whether a route's file or handler belongs to another service's sign-in (Activepieces's
/// `mcp/oauth/client/mcp-oauth-register.controller.ts` serves `POST /register`), or its body is
/// an OAuth client's registration (`redirect_uris`, `client_name`: SilverBullet's `POST
/// /.auth/register` in `mcp_oauth.rs`, Milestone 550, tentative number).
fn foreign_route(top: &Path, r: &crate::writescan::Route) -> bool {
    let words = |f: &str| -> bool {
        f.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| ["oauth", "oidc", "saml", "sso", "oauth2"].contains(&w))
    };
    words(&r.file)
        || words(&r.handler)
        || r.handler_at.as_ref().is_some_and(|(f, _)| words(f))
        || crate::bodyscan::route_fields(top, r).is_some_and(|f| {
            f.iter().any(|x| {
                matches!(
                    x.name.to_ascii_lowercase().replace('-', "_").as_str(),
                    "redirect_uris" | "client_name" | "grant_types" | "token_endpoint_auth_method"
                )
            })
        })
}

fn first_user_path(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    let parts: Vec<&str> = low
        .trim_end_matches('/')
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let Some(last) = parts.last() else {
        return false;
    };
    let setup = |p: &&str| {
        let p = p.trim_start_matches(['.', '_']);
        matches!(
            p,
            "setup" | "set-up" | "install" | "installer" | "onboarding" | "onboard" | "wizard"
        )
    };
    let finish = FINISH_WORDS.contains(last) && parts[..parts.len() - 1].iter().any(setup);
    !low.contains('{')
        && (SETUP_WORDS.contains(last) || finish)
        && !parts.iter().any(|p| {
            p.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| NOT_FIRST_USER.contains(&w))
        })
}

/// One way to an account that the plan signs in as (Milestone 493, tentative number): the
/// user, its address, its password, and the request that makes it, if one does.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub user: String,
    pub email: Option<String>,
    pub pw: String,
    /// Milestone 496 (tentative number): the plan's lines before the `firstuser` request
    /// that makes the user: the reads of a value that its body takes (a setup token).
    pub before: Vec<String>,
    /// `(path, body)` of a `POST` that makes the first user.
    pub first: Option<(String, String)>,
    pub why: String,
}

/// The JSON request schema of an operation.
fn request_schema<'a>(spec: &'a Value, op: &'a Value) -> Option<&'a Value> {
    let rb = resolve(spec, op.get("requestBody")?);
    rb.get("content")?
        .as_object()?
        .iter()
        .find(|(k, _)| k.contains("json"))
        .and_then(|(_, m)| m.get("schema"))
}

/// The fields of an operation's JSON body.
fn op_fields(spec: &Value, op: &Value) -> Vec<crate::bodyscan::Field> {
    let Some(sch) = request_schema(spec, op) else {
        return Vec::new();
    };
    let res = |v: &Value| resolve(spec, v).clone();
    crate::bodyscan::from_schema(sch, &res)
}

/// The first user that an OpenAPI description's setup or sign-up operation makes: a `POST`
/// whose last part says so (or whose tag is `setup`, `install` or `onboarding`), with a JSON body
/// that takes a password. Milestone 496 (tentative number): a body that takes a token which
/// another request gives gets the requests that read it first ([`token_source`]), and an
/// account whose body has an address and no user name signs in with the address.
fn setup_op(top: &Path, spec: &Value) -> Option<Account> {
    let paths = spec.get("paths")?.as_object()?;
    let mut names: Vec<&String> = paths.keys().collect();
    names.sort();
    names.into_iter().find_map(|p| {
        let op = paths[p].get("post")?;
        let tagged = op.get("tags").and_then(Value::as_array).is_some_and(|t| {
            t.iter().filter_map(Value::as_str).any(|t| {
                matches!(
                    t.to_ascii_lowercase().as_str(),
                    "setup" | "install" | "installation" | "onboarding"
                )
            })
        });
        if !(first_user_path(p) || (tagged && !p.contains('{'))) {
            return None;
        }
        let fields = op_fields(spec, op);
        let mut body = crate::bodyscan::account_body(
            &fields,
            crate::bodyscan::FIRST_USER,
            Some(crate::bodyscan::FIRST_EMAIL),
            crate::bodyscan::FIRST_PASSWORD,
        )?;
        let base = spec_base(spec);
        let path = format!("{base}{p}");
        let mut before = Vec::new();
        let mut why = format!("the first user that the description's POST {path} makes");
        if let Some(field) = crate::bodyscan::token_field(&fields) {
            if let Some((lines, var, how)) = token_source(top, spec, p, &field) {
                if let Ok(Value::Object(mut o)) = serde_json::from_str::<Value>(&body) {
                    o.insert(field.clone(), Value::from(format!("{{{var}}}")));
                    body = Value::Object(o).to_string();
                }
                before = lines;
                why.push_str(&format!(", with the {field} {how}"));
            }
        }
        let user = if !crate::bodyscan::names_a_user(&fields)
            && crate::bodyscan::takes_an_email(&fields)
        {
            crate::bodyscan::FIRST_EMAIL
        } else {
            crate::bodyscan::FIRST_USER
        };
        Some(Account {
            user: user.into(),
            email: Some(crate::bodyscan::FIRST_EMAIL.into()),
            pw: crate::bodyscan::FIRST_PASSWORD.into(),
            before,
            first: Some((path.clone(), body)),
            why,
        })
    })
}

/// Last words of a `GET` that may give an app's public settings to a client without a session.
const PUBLIC_SETTINGS: &[&str] = &[
    "properties",
    "property",
    "settings",
    "setting",
    "config",
    "configuration",
    "bootstrap",
    "site",
    "environment",
];

/// Milestone 496 (tentative number): where a setup body's token comes from (Metabase's
/// `POST /api/setup` takes `token`, the `setup-token` of `GET /api/session/properties`): up to
/// three `GET`s of the description without a parameter, each a `firstuser` line with a `keep`
/// of the token's field, in this order:
///
/// - a `GET` whose answer's schema names the field;
/// - a `GET` under the setup's own path;
/// - a `GET` whose description says that it answers without a sign-in (`public`, `no user is
///   logged in`, `unauthenticated`), and whose last word names settings (`properties`,
///   `settings`, `config`);
/// - a `GET` whose last word names settings.
///
/// The field's name in the answer is the one that the description names, else the spelling of
/// `<setup word><token field>` that the repository's code uses most (`setup-token`), else the
/// body's field. `hydo-drive init` sends each `GET` in turn until the field is kept. Returns
/// the lines, the kept name, and how.
fn token_source(
    top: &Path,
    spec: &Value,
    setup: &str,
    field: &str,
) -> Option<(Vec<String>, String, String)> {
    let paths = spec.get("paths")?.as_object()?;
    let word = setup
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let repo = repo_spelling(top, &word, field);
    let keys: Vec<String> = repo
        .iter()
        .cloned()
        .chain(std::iter::once(field.to_string()))
        .collect();
    let mut cands: Vec<(u8, String, String)> = Vec::new();
    for (p, ops) in paths {
        let Some(op) = ops.get("get") else {
            continue;
        };
        if p.contains('{')
            || op
                .get("parameters")
                .and_then(Value::as_array)
                .is_some_and(|a| {
                    a.iter().any(|x| {
                        resolve(spec, x)
                            .get("required")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    })
                })
        {
            continue;
        }
        let flat = |k: &str| -> String {
            k.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase()
        };
        let named = answer_schema(spec, op).and_then(|sch| {
            props_of(spec, sch)
                .into_iter()
                .map(|(k, _)| k.clone())
                .find(|k| keys.iter().any(|x| flat(x) == flat(k)))
        });
        let low = p.to_ascii_lowercase();
        let last = low.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let text = format!(
            "{} {}",
            op.get("summary").and_then(Value::as_str).unwrap_or(""),
            op.get("description").and_then(Value::as_str).unwrap_or("")
        )
        .to_ascii_lowercase();
        let public = [
            "public",
            "no user is logged in",
            "not logged in",
            "unauthenticated",
            "anonymous",
            "without a session",
            "without authentication",
        ]
        .iter()
        .any(|w| text.contains(w));
        let settings = PUBLIC_SETTINGS.contains(&last);
        let rank = if let Some(k) = named {
            cands.push((0, p.clone(), k));
            continue;
        } else if !word.is_empty() && low.split('/').any(|part| part == word) {
            1
        } else if public && settings {
            2
        } else if settings {
            3
        } else {
            continue;
        };
        cands.push((rank, p.clone(), keys[0].clone()));
    }
    token_lines(cands, &repo, &spec_base(spec), "the description names")
}

/// The `firstuser GET` and `keep` lines of up to three reads of a setup token, best first
/// (`cands`: rank, path, the answer's field), the kept name, and how. `named` says where a read
/// of rank 0 has the field.
fn token_lines(
    mut cands: Vec<(u8, String, String)>,
    repo: &Option<String>,
    base: &str,
    named: &str,
) -> Option<(Vec<String>, String, String)> {
    cands.sort();
    if cands.is_empty() {
        return None;
    }
    let key = cands[0].2.clone();
    let var: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .to_ascii_lowercase();
    if var.is_empty() || matches!(var.as_str(), "id" | "v" | "sid" | "ref" | "jid") {
        return None;
    }
    let mut lines = Vec::new();
    let mut gets = Vec::new();
    for (rank, p, k) in cands.iter().take(3) {
        lines.push(format!("  firstuser GET {base}{p}"));
        lines.push(format!(
            "  keep {var} {}",
            if *rank == 0 { k } else { &key }
        ));
        gets.push(format!("GET {base}{p}"));
    }
    let from = match (repo, cands[0].0) {
        (_, 0) => format!("that {named}"),
        (Some(r), _) => format!("named {r} in the repository's code"),
        (None, _) => "of the same name".to_string(),
    };
    Some((
        lines,
        var,
        format!("{from}, read from {}", gets.join(", else ")),
    ))
}

/// The spelling of `<word><field>` (`setup-token`, `setup_token`, `setupToken`) that the
/// repository's code uses most, files whose path names `word` read first; None when no file of
/// the first 3,000 source files names it.
fn repo_spelling(top: &Path, word: &str, field: &str) -> Option<String> {
    if word.is_empty() || field.is_empty() {
        return None;
    }
    let mut all = Vec::new();
    files_under(top, 7, &mut all);
    let code = |p: &PathBuf| {
        p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
            matches!(
                x,
                "clj"
                    | "cljs"
                    | "cljc"
                    | "ts"
                    | "tsx"
                    | "js"
                    | "jsx"
                    | "mjs"
                    | "py"
                    | "go"
                    | "rb"
                    | "java"
                    | "kt"
                    | "rs"
                    | "php"
                    | "ex"
                    | "exs"
                    | "cs"
                    | "scala"
            )
        })
    };
    let mut files: Vec<PathBuf> = all.into_iter().filter(code).collect();
    files.sort_by_key(|p| {
        !p.strip_prefix(top)
            .unwrap_or(p)
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains(word)
    });
    let re = regex::Regex::new(&format!(
        r"(?i)\b{}[-_]?{}\b",
        regex::escape(word),
        regex::escape(field)
    ))
    .ok()?;
    let mut count: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for f in files.iter().take(3000) {
        if std::fs::metadata(f).map(|m| m.len()).unwrap_or(u64::MAX) > 256_000 {
            continue;
        }
        let Ok(t) = std::fs::read_to_string(f) else {
            continue;
        };
        for m in re.find_iter(&t) {
            *count.entry(m.as_str().to_string()).or_default() += 1;
        }
    }
    count
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(k, _)| k)
}

/// Milestone 501 (tentative number): where a setup body's token comes from when no OpenAPI
/// description lists the reads: the `GET` routes of the code ([`crate::writescan::scan_gets`])
/// without a parameter, up to three, in this order:
///
/// - a `GET` whose handler's code names the field (its next 60 lines);
/// - a `GET` under the setup's own path, or beside it (`GET /api/onboarding/status` beside
///   `POST /api/onboarding/setup`);
/// - a `GET` whose last word names settings (`properties`, `settings`, `config`).
///
/// The field's name in the answer is the spelling of `<setup word><token field>` that the
/// repository's code uses most, else the body's field.
fn route_token_source(
    top: &Path,
    gets: &[crate::writescan::Route],
    setup: &str,
    field: &str,
) -> Option<(Vec<String>, String, String)> {
    let low_setup = setup.trim_end_matches('/').to_ascii_lowercase();
    let (parent, word) = low_setup.rsplit_once('/').unwrap_or(("", &low_setup));
    let repo = repo_spelling(top, word, field);
    let keys: Vec<String> = repo
        .iter()
        .cloned()
        .chain(std::iter::once(field.to_string()))
        .collect();
    let mut cands: Vec<(u8, String, String)> = Vec::new();
    for g in gets {
        let p = g.path.trim_end_matches('/');
        if !p.starts_with('/') || p.split('/').any(is_param) || cands.iter().any(|c| c.1 == p) {
            continue;
        }
        let low = p.to_ascii_lowercase();
        let last = low.rsplit('/').next().unwrap_or("");
        let (file, line) = g.handler_at.clone().unwrap_or((g.file.clone(), g.line));
        let code: String = std::fs::read_to_string(top.join(&file))
            .map(|t| {
                t.lines()
                    .skip(line.saturating_sub(1))
                    .take(60)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let rank = if keys.iter().any(|k| code.contains(k.as_str())) {
            0
        } else if (!word.is_empty() && low.split('/').any(|part| part == word))
            || (!parent.is_empty() && low.rsplit_once('/').is_some_and(|(pp, _)| pp == parent))
        {
            1
        } else if PUBLIC_SETTINGS.contains(&last) {
            2
        } else {
            continue;
        };
        cands.push((rank, p.to_string(), keys[0].clone()));
    }
    token_lines(cands, &repo, "", "its handler's code names")
}

/// The first user that a setup or sign-up route of the scan makes, with the body that its code
/// validates, else a guessed one. Milestone 501 (tentative number): a body that takes a token
/// reads it first from a `GET` of the code ([`route_token_source`]).
fn setup_route(top: &Path, w: &crate::writescan::Writes) -> Option<Account> {
    // Milestone 505 (tentative number): a setup's or an onboarding's request before a
    // sign-up's, because an app makes its first user there and may turn its sign-up off
    // (KitchenOwl's `POST /api/onboarding`, and `POST /api/auth/signup` only with
    // `OPEN_REGISTRATION`)
    let signup_word = |p: &str| {
        let last = p.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        matches!(
            last.to_ascii_lowercase().as_str(),
            "register" | "signup" | "sign-up" | "sign_up"
        )
    };
    // ... and not one of another service's sign-in ([`foreign_route`])
    let r = w
        .routes
        .iter()
        .filter(|r| {
            r.method == "POST"
                && r.path.starts_with('/')
                && first_user_path(&r.path)
                && !foreign_route(top, r)
        })
        .min_by_key(|r| signup_word(&r.path))
        .or_else(|| signup_by_handler(top, w))?;
    let (u, e, pw) = (
        crate::bodyscan::FIRST_USER,
        crate::bodyscan::FIRST_EMAIL,
        crate::bodyscan::FIRST_PASSWORD,
    );
    let fields = crate::bodyscan::route_fields(top, r);
    let (mut body, from) = match fields
        .as_ref()
        .and_then(|f| crate::bodyscan::account_body(f, u, Some(e), pw))
    {
        Some(b) => (b, "its body from the code"),
        None => (
            serde_json::json!({"name": u, "username": u, "email": e, "password": pw}).to_string(),
            "a guessed body",
        ),
    };
    let mut why = format!(
        "the first user that the route POST {} makes ({}:{}, {from})",
        r.path, r.file, r.line
    );
    let mut before = Vec::new();
    if let Some(field) = fields.as_deref().and_then(crate::bodyscan::token_field) {
        let gets = crate::writescan::scan_gets(top);
        if let Some((lines, var, how)) = route_token_source(top, &gets, &r.path, &field) {
            if let Ok(Value::Object(mut o)) = serde_json::from_str::<Value>(&body) {
                o.insert(field.clone(), Value::from(format!("{{{var}}}")));
                body = Value::Object(o).to_string();
            }
            before = lines;
            why.push_str(&format!(", with the {field} {how}"));
        }
    }
    let user = if fields
        .as_deref()
        .is_some_and(|f| !crate::bodyscan::names_a_user(f) && crate::bodyscan::takes_an_email(f))
    {
        e
    } else {
        u
    };
    Some(Account {
        user: user.into(),
        email: Some(e.into()),
        pw: pw.into(),
        before,
        first: Some((r.path.clone(), body)),
        why,
    })
}

/// Milestone 503 (tentative number): a sign-up route whose path does not say so but whose
/// handler does (Ghostfolio's `POST /api/v1/user`, handled by `signupUser`): a `POST` without a
/// path parameter whose handler's words include `signup` or `register`.
fn signup_by_handler<'a>(
    top: &Path,
    w: &'a crate::writescan::Writes,
) -> Option<&'a crate::writescan::Route> {
    w.routes.iter().find(|r| {
        let h = r.handler.to_ascii_lowercase().replace(['_', '-'], "");
        r.method == "POST"
            && r.path.starts_with('/')
            && !foreign_route(top, r)
            && !r.path.contains('{')
            && !r.path.contains("/:")
            && (h.contains("signup") || h.starts_with("register"))
            && !r
                .path
                .to_ascii_lowercase()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|p| NOT_FIRST_USER.contains(&p))
    })
}

/// Milestone 503 (tentative number): an account without a password. The app's sign-up takes no
/// password and answers with a token, which its sign-in route takes as its only required field
/// (Ghostfolio: `POST /api/v1/user` answers `accessToken`, and `POST /api/v1/auth/anonymous`
/// takes `{"accessToken": ...}` and answers the session's `authToken`). The plan makes the user
/// once (`firstuser`), keeps the token, and signs in with it. Returns the lines and how.
fn token_signup(top: &Path, w: &crate::writescan::Writes) -> Option<(Vec<String>, String)> {
    // Milestone 550 (tentative number): never another service's registration (SilverBullet's
    // `POST /.auth/register` registers an OAuth client of its MCP server)
    let up = w
        .routes
        .iter()
        .find(|r| {
            r.method == "POST"
                && r.path.starts_with('/')
                && first_user_path(&r.path)
                && !foreign_route(top, r)
        })
        .or_else(|| signup_by_handler(top, w))?;
    let fields = crate::bodyscan::route_fields(top, up).unwrap_or_default();
    if fields
        .iter()
        .any(|f| crate::bodyscan::is_password(&f.name) || crate::bodyscan::is_email(f))
    {
        return None;
    }
    let body = if fields.iter().any(|f| f.required) {
        crate::bodyscan::account_body(
            &fields,
            crate::bodyscan::FIRST_USER,
            None,
            crate::bodyscan::FIRST_PASSWORD,
        )
        .or_else(|| crate::bodyscan::item_body(&fields))?
    } else {
        "{}".to_string()
    };
    let words = |p: &str| -> Vec<String> {
        p.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect()
    };
    const SIGNIN: &[&str] = &[
        "auth",
        "login",
        "signin",
        "session",
        "sessions",
        "authenticate",
        "anonymous",
    ];
    let mut best: Option<(usize, &crate::writescan::Route, String)> = None;
    for r in &w.routes {
        if r.method != "POST"
            || !r.path.starts_with('/')
            || r.path.contains('{')
            || r.path.contains("/:")
            || r.path == up.path
            || r.path.starts_with(&format!("{}/", up.path))
        {
            continue;
        }
        let ws = words(&r.path);
        if ws
            .iter()
            .any(|x| NOT_FIRST_USER.contains(&x.as_str()) && x != "token")
            || !ws.iter().any(|x| SIGNIN.contains(&x.as_str()))
        {
            continue;
        }
        let Some(f) = crate::bodyscan::route_fields(top, r) else {
            continue;
        };
        let req: Vec<&crate::bodyscan::Field> = f.iter().filter(|x| x.required).collect();
        let [one] = req.as_slice() else {
            continue;
        };
        let low = one.name.to_ascii_lowercase();
        if one.kind != crate::bodyscan::Kind::Str
            || !(low.contains("token") || low.ends_with("key"))
            || ["refresh", "reset", "code", "password"]
                .iter()
                .any(|x| low.contains(x))
        {
            continue;
        }
        let rank = ws
            .iter()
            .position(|x| SIGNIN.contains(&x.as_str()))
            .unwrap_or(9);
        if best.as_ref().is_none_or(|b| rank < b.0) {
            best = Some((rank, r, one.name.clone()));
        }
    }
    let (_, signin, field) = best?;
    let var: String = field
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if var.is_empty() || matches!(var.as_str(), "id" | "v" | "sid" | "ref" | "jid") {
        return None;
    }
    let login = serde_json::json!({ field.clone(): format!("{{{var}}}") }).to_string();
    Some((
        vec![
            format!("  firstuser POST {} {body}", up.path),
            format!("  keep {var} {field}"),
            format!("  login POST {} {login}", signin.path),
        ],
        format!(
            "the user that POST {} makes ({}:{}), which answers with its {field}, signed in by POST {} ({}:{}) with it",
            up.path, up.file, up.line, signin.path, signin.file, signin.line
        ),
    ))
}

/// Words that are no user's name or password in a sentence of a guide.
const NOT_A_VALUE: &[&str] = &[
    "the",
    "a",
    "an",
    "is",
    "and",
    "or",
    "of",
    "to",
    "for",
    "with",
    "set",
    "from",
    "that",
    "this",
    "you",
    "your",
    "be",
    "default",
    "here",
    "below",
    "above",
    "same",
    "new",
    "name",
    "user",
    "users",
    "account",
    "accounts",
    "field",
    "fields",
    "login",
    "password",
    "passwords",
    "email",
    "e-mail",
    "are",
    "will",
    "must",
    "should",
    "can",
    "as",
    "in",
    "on",
    "it",
    "by",
    "then",
    "first",
    "admin's",
    "which",
    "when",
    "if",
    "variable",
    "env",
    "environment",
    "value",
    "values",
    "credentials",
    "required",
    "optional",
    "provided",
    "given",
    "chosen",
    "address",
    "stored",
];

/// A user and a password that the repository's guide documents as the app's default: a line
/// of `README*`, `INSTALL*`, `SETUP*` or a Markdown file under `docs/` that speaks of a default,
/// an initial or a first account, or of signing in, and names both. Placeholders (`<user>`,
/// `your-password`, `${VAR}`) do not count.
pub fn documented_default(top: &Path) -> Option<(String, String, String)> {
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(top) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for p in v {
            let n = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if (n.starts_with("readme") || n.starts_with("install") || n.starts_with("setup"))
                && (n.ends_with(".md")
                    || n.ends_with(".mdx")
                    || n.ends_with(".rst")
                    || !n.contains('.'))
            {
                files.push(p);
            }
        }
    }
    let mut stack = vec![(top.join("docs"), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for p in v {
            if p.is_dir() && depth < 3 {
                stack.push((p, depth + 1));
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| matches!(x, "md" | "mdx"))
                && files.len() < 400
            {
                files.push(p);
            }
        }
    }
    let context = regex::Regex::new(
        r"(?i)\b(default|initial|first|log ?in|sign ?in|credentials?|account|administrator|admin)\b",
    )
    .ok()?;
    let user_re = regex::Regex::new(
        r"(?i)\b(?:user ?name|user|login|e-?mail)\s*(?:is|of|:|=|-)?\s*([A-Za-z0-9_.@+-]{2,64})",
    )
    .ok()?;
    let pw_re = regex::Regex::new(r"(?i)\bpassword\s*(?:is|of|:|=|-)?\s*([^\s,;)]{3,64})").ok()?;
    let value = |v: &str| -> Option<String> {
        let v = v.trim_end_matches(['.', ':', '!', '?']).trim_matches('_');
        let low = v.to_ascii_lowercase();
        let placeholder = v.contains(['<', '>', '$', '{', '}', '[', ']', '/', '\\'])
            || [
                "your",
                "xxx",
                "***",
                "example",
                "changeme",
                "change-me",
                "secret",
                "placeholder",
            ]
            .iter()
            .any(|w| low.contains(w) && !matches!(low.as_str(), "changeme"))
            || NOT_A_VALUE.contains(&low.as_str());
        (!placeholder && v.len() >= 2).then(|| v.to_string())
    };
    for f in files {
        let Ok(meta) = std::fs::metadata(&f) else {
            continue;
        };
        if meta.len() > 512_000 {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let raw: Vec<&str> = text.lines().collect();
        let lines: Vec<String> = raw
            .iter()
            .map(|l| l.replace(['*', '`', '"', '\''], " ").replace("  ", " "))
            .collect();
        for (k, l) in lines.iter().enumerate() {
            if !context.is_match(l) {
                continue;
            }
            let near = format!("{l} {}", lines.get(k + 1).map(String::as_str).unwrap_or(""));
            let u = user_re
                .captures_iter(l)
                .find_map(|c| value(c.get(1)?.as_str()));
            let p = pw_re
                .captures_iter(&near)
                .find_map(|c| value(c.get(1)?.as_str()));
            if let (Some(u), Some(p)) = (u, p) {
                let at = format!("{}:{}", f.strip_prefix(top).unwrap_or(&f).display(), k + 1);
                return Some((u, p, at));
            }
            // Milestone 550 (tentative number): the account in a code block that follows the
            // line, one name and value per line (Shiori's docs/Usage.md: "we can use the default
            // user to access web interface:", then `username: shiori` and `password: gopher`)
            if let Some((u, p, at)) = block_account(&raw, k, &user_re, &pw_re, &value) {
                let at = format!("{}:{}", f.strip_prefix(top).unwrap_or(&f).display(), at + 1);
                return Some((u, p, at));
            }
        }
    }
    None
}

/// Milestone 550 (tentative number): an API key that the app reads from a file and writes there
/// with a random value when the file is missing (Etherpad's `./APIKEY.txt`): the file's name as
/// the code gives it, where (`file:line`), and the header that the API takes it in, if the code
/// says (`x-...api-key`, else `Authorization` when the code compares the key with it).
#[derive(Debug, Clone, PartialEq)]
pub struct KeyFile {
    pub name: String,
    pub at: String,
    pub header: Option<String>,
}

/// Each source file of a repository that [`key_file`] reads, given to `each` with its path
/// relative to `top`, at most `limit` files.
fn each_source(top: &Path, limit: usize, each: &mut dyn FnMut(&str, &str)) {
    const EXT: &[&str] = &[
        "ts", "js", "mjs", "cjs", "py", "go", "rs", "rb", "php", "java", "kt", "cs",
    ];
    let mut seen = 0;
    let mut stack = vec![(top.to_path_buf(), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for p in v {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() {
                if depth < 10
                    && !n.starts_with('.')
                    && !matches!(
                        n,
                        "node_modules" | "dist" | "build" | "vendor" | "target" | "venv" | "hydo"
                    )
                    && !n.contains("test")
                {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !EXT.contains(&ext) || n.contains(".test.") || n.contains(".spec.") {
                continue;
            }
            seen += 1;
            if seen > limit {
                return;
            }
            let small = std::fs::metadata(&p).is_ok_and(|m| m.len() < 1_000_000);
            if let Some(t) = small.then(|| std::fs::read_to_string(&p).ok()).flatten() {
                each(&p.strip_prefix(top).unwrap_or(&p).display().to_string(), &t);
            }
        }
    }
}

/// Milestone 550 (tentative number): the API key file of the app's code ([`KeyFile`]): a file
/// name that says `apikey` (`api_key`, `api-key`) with an extension, in a source file that
/// reads it and writes it.
pub fn key_file(top: &Path) -> Option<KeyFile> {
    let lit = regex::Regex::new(
        r#"["'`]((?:\.{0,2}/)?[\w./-]*(?i:api[_-]?key)[\w-]*\.(?:txt|key|secret|token))["'`]"#,
    )
    .ok()?;
    let reads = regex::Regex::new(
        r"readFileSync|readFile\b|ReadFile|read_to_string|fs::read\b|file_get_contents|File\.read|open\(",
    )
    .ok()?;
    let writes = regex::Regex::new(
        r"writeFileSync|writeFile\b|WriteFile|fs::write\b|file_put_contents|File\.write|open\([^)]*['\x22]w",
    )
    .ok()?;
    let header_re = regex::Regex::new(r#"(?i)["'`](x-[a-z0-9-]*api-?key)["'`]"#).ok()?;
    let mut found: Option<(String, usize, String)> = None;
    let (mut named, mut authorization) = (None, false);
    each_source(top, 20_000, &mut |f, t| {
        if found.is_none() && reads.is_match(t) && writes.is_match(t) {
            if let Some(m) = lit.captures(t).and_then(|c| c.get(1)) {
                let line = t[..m.start()].matches('\n').count() + 1;
                found = Some((f.to_string(), line, m.as_str().to_string()));
            }
        }
        if named.is_none() {
            named = header_re.captures(t).map(|c| c[1].to_string());
        }
        authorization |= t.lines().any(|l| {
            let l = l.to_ascii_lowercase();
            (l.contains("apikey") || l.contains("api_key")) && l.contains("authorization")
        });
    });
    let (file, line, name) = found?;
    Some(KeyFile {
        name,
        at: format!("{file}:{line}"),
        header: named.or_else(|| authorization.then(|| "Authorization".to_string())),
    })
}

/// Milestone 550 (tentative number): the text of the file that the manifest binds into service
/// `svc` at a path whose last part is `base` (a Compose bind mount: a mount of a root file or
/// text), read from the manifest's folder `dir`.
pub fn bound_text(manifest_text: &str, dir: &Path, svc: &str, base: &str) -> Option<String> {
    let v = hydo_manifest::yaml::parse_yaml(manifest_text, "hydo.yaml").ok()?;
    let s = v["services"]
        .as_array()?
        .iter()
        .find(|s| s["name"].as_str() == Some(svc))?;
    let src = s["mounts"].as_array()?.iter().find_map(|m| {
        let dst = m["dst"].as_str()?;
        (dst.rsplit('/').next() == Some(base)).then(|| m["src"].as_str())?
    })?;
    if let Some(t) = v["root"]["text"].get(src).and_then(Value::as_str) {
        return Some(t.to_string());
    }
    let from = v["root"]["files"]
        .as_array()?
        .iter()
        .find(|f| f["dst"].as_str() == Some(src))?["src"]
        .as_str()?
        .to_string();
    std::fs::read_to_string(dir.join(from)).ok()
}

/// Milestone 550 (tentative number): the user and the password of a fenced code block that
/// starts within three lines after line `k` (its first eight lines, each read on its own: a
/// user's name on one line and the password on another), and the line of the user's name.
fn block_account(
    raw: &[&str],
    k: usize,
    user_re: &regex::Regex,
    pw_re: &regex::Regex,
    value: &dyn Fn(&str) -> Option<String>,
) -> Option<(String, String, usize)> {
    let fence = |l: &str| {
        let t = l.trim_start();
        t.starts_with("```") || t.starts_with("~~~")
    };
    let start = (k + 1..(k + 4).min(raw.len())).find(|&i| fence(raw[i]))?;
    let (mut u, mut p) = (None, None);
    for (i, l) in raw.iter().enumerate().skip(start + 1).take(8) {
        if fence(l) {
            break;
        }
        let l = l.replace(['*', '`', '"', '\''], " ");
        if p.is_none() {
            p = pw_re
                .captures_iter(&l)
                .find_map(|c| value(c.get(1)?.as_str()));
            if p.is_some() {
                continue;
            }
        }
        if u.is_none() {
            u = user_re
                .captures_iter(&l)
                .find_map(|c| value(c.get(1)?.as_str()))
                .map(|v| (v, i));
        }
    }
    let ((u, at), p) = (u?, p?);
    Some((u, p, at))
}

/// Milestone 493 (tentative number): the accounts that the plan may sign in as when the Compose
/// file names none, in this order: the first user that the description's setup or sign-up
/// operation makes, the one that a setup or sign-up route of the scan makes, and the default
/// account that the repository's guide documents.
pub fn accounts(top: &Path, spec: Option<&Value>, w: &crate::writescan::Writes) -> Vec<Account> {
    let mut out = Vec::new();
    if let Some(a) = spec.and_then(|s| setup_op(top, s)) {
        out.push(a);
    }
    if out.is_empty() {
        if let Some(a) = setup_route(top, w) {
            out.push(a);
        }
    }
    if let Some((u, pw, at)) = documented_default(top) {
        out.push(Account {
            email: u.contains('@').then(|| u.clone()),
            user: u,
            pw,
            before: Vec::new(),
            first: None,
            why: format!("the default account that {at} documents"),
        });
    }
    out
}

/// The sign-in request of an account: the description's sign-in operation, else a sign-in
/// route of the scan with the body that its code validates (else a guessed body). Its line,
/// whether a description or the code gave its body, and how.
fn account_login(
    top: &Path,
    spec: Option<&Value>,
    w: &crate::writescan::Writes,
    a: &Account,
) -> Option<(String, bool, String)> {
    if let Some(spec) = spec {
        let user = match &a.email {
            Some(e) if login_takes_only_email(spec) => e.as_str(),
            _ => a.user.as_str(),
        };
        if let Some((path, body, _)) = login_op(spec, user, &a.pw) {
            return Some((
                format!("  login POST {path} {body}"),
                true,
                format!("the description's POST {path}"),
            ));
        }
    }
    let sign_in = |r: &&crate::writescan::Route, by_handler: bool| {
        let last = r
            .path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        // Milestone 505 (tentative number): or a route whose handler says it signs in, at a
        // path that does not (KitchenOwl's `POST /api/auth`, handled by `login`)
        let h = r.handler.to_ascii_lowercase().replace(['_', '-'], "");
        let named = if by_handler {
            matches!(
                h.as_str(),
                "login" | "signin" | "authenticate" | "loginuser" | "userlogin"
            )
        } else {
            matches!(
                last.as_str(),
                "login"
                    | "signin"
                    | "sign-in"
                    | "sign_in"
                    | "session"
                    | "sessions"
                    | "authenticate"
            )
        };
        r.method == "POST"
            && !r.path.contains('{')
            && r.path.starts_with('/')
            && named
            && !r
                .path
                .to_ascii_lowercase()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|x| ["oauth", "oidc", "saml", "sso", "2fa", "mfa", "otp"].contains(&x))
    };
    let r = w
        .routes
        .iter()
        .find(|r| sign_in(r, false))
        .or_else(|| w.routes.iter().find(|r| sign_in(r, true)))?;
    let coded = crate::bodyscan::route_fields(top, r)
        .and_then(|f| crate::bodyscan::account_body(&f, &a.user, a.email.as_deref(), &a.pw));
    let (body, sure, from) = match coded {
        Some(b) => (b, true, "its body from the code"),
        None => {
            let mut m = Map::new();
            m.insert("username".into(), a.user.clone().into());
            if let Some(e) = &a.email {
                m.insert("email".into(), e.clone().into());
            }
            m.insert("password".into(), a.pw.clone().into());
            (Value::Object(m).to_string(), false, "a guessed body")
        }
    };
    Some((
        format!("  login POST {} {body}", r.path),
        sure,
        format!(
            "the sign-in route POST {} ({}:{}, {from})",
            r.path, r.file, r.line
        ),
    ))
}

/// Whether the description's sign-in takes an address and no user name.
fn login_takes_only_email(spec: &Value) -> bool {
    let Some(paths) = spec.get("paths").and_then(Value::as_object) else {
        return false;
    };
    paths.iter().any(|(p, ops)| {
        let last = p.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let Some(op) = ops.get("post") else {
            return false;
        };
        matches!(
            last,
            "login" | "signin" | "sign-in" | "session" | "sessions" | "authenticate"
        ) && {
            let f = op_fields(spec, op);
            f.iter().any(crate::bodyscan::is_email)
                && !f.iter().any(|f| crate::bodyscan::is_user_name(&f.name))
        }
    })
}

/// Milestone 493 (tentative number): the plan's sign-in when the Compose file names no account:
/// one `login` line per account, each after the `firstuser` request that makes it, and `token
/// auto`. `hydo-drive init` signs in with the first that works. The lines, how, and whether the
/// sign-in's body comes from a description or the code (else it is a guess).
pub fn first_user_signin(
    top: &Path,
    spec: Option<&Value>,
    w: &crate::writescan::Writes,
) -> Option<(Vec<String>, String, bool)> {
    let mut lines = vec![
        "  # the first user (hydo onboard --auto): hydo-drive init signs in with the first login that works"
            .to_string(),
    ];
    let mut how = Vec::new();
    let mut sure = false;
    // Milestone 503 (tentative number): an account that a token signs in, first
    if let Some((l, h)) = token_signup(top, w) {
        lines.extend(l);
        how.push(h);
        sure = true;
    }
    for a in accounts(top, spec, w) {
        let Some((login, coded, via)) = account_login(top, spec, w, &a) else {
            continue;
        };
        lines.extend(a.before.iter().cloned());
        if let Some((path, body)) = &a.first {
            lines.push(format!("  firstuser POST {path} {body}"));
        }
        lines.push(login);
        how.push(format!("{}, through {via}", a.why));
        sure |= coded;
    }
    if how.is_empty() {
        return None;
    }
    lines.push("  token auto".into());
    Some((lines, how.join("; else "), sure))
}

/// Milestone 496 (tentative number): what the repository says about the item that the app is
/// about, for [`main_score`]: the words of the README's head (its first 80 lines, without
/// links' addresses and pictures) and of its title, the app's name.
#[derive(Debug, Clone, Default)]
pub struct MainHints {
    readme: Vec<String>,
    title: Vec<String>,
}

/// Collections that hold an account's or an administrator's things, a part of another item,
/// or files, rather than the item that the app is about.
const NOT_MAIN: &[&str] = &[
    "user",
    "group",
    "member",
    "role",
    "permission",
    "invite",
    "invitation",
    "token",
    "key",
    "apikey",
    "webhook",
    "notification",
    "setting",
    "session",
    "integration",
    "plugin",
    "label",
    "tag",
    "favorite",
    "attachment",
    "file",
    "upload",
    "comment",
    "share",
    "audit",
    "log",
    "auth",
    "account",
    "admin",
    "workspace",
    "tenant",
    "preference",
    "subscription",
    "service",
    "connection",
    "provider",
    "credential",
    // Milestone 501 (tentative number): a connection to an outside data store (Metabase's
    // `POST /api/database` needs an engine that the description does not list)
    "database",
    "datasource",
];

/// A collection's word in the singular, lowercase, without separators: `/api/pages` → `page`,
/// `native-query-snippet` → `nativequerysnippet`.
pub(crate) fn singular(word: &str) -> String {
    let w: String = word
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if let Some(x) = w.strip_suffix("ies") {
        if !x.is_empty() {
            return format!("{x}y");
        }
    }
    for suf in ["sses", "shes", "ches", "xes"] {
        if w.ends_with(suf) {
            return w[..w.len() - 2].to_string();
        }
    }
    match w.strip_suffix('s') {
        Some(x) if !w.ends_with("ss") && x.len() > 1 => x.to_string(),
        _ => w,
    }
}

impl MainHints {
    /// Whether the README's head or its title names the word (in the singular).
    pub fn names(&self, word: &str) -> bool {
        self.readme.iter().chain(&self.title).any(|w| w == word)
    }

    /// The README's head and title, or nothing without a README.
    pub fn of(top: &Path) -> MainHints {
        let mut v: Vec<PathBuf> = std::fs::read_dir(top)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        v.sort();
        let Some(text) = v
            .iter()
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().starts_with("readme"))
            })
            .and_then(|p| std::fs::read_to_string(p).ok())
        else {
            return MainHints::default();
        };
        let link = regex::Regex::new(r"!?\[([^\]]*)\]\([^)]*\)").expect("a fixed pattern");
        let tag = regex::Regex::new(r"<[^>]*>").expect("a fixed pattern");
        let words = |l: &str| -> Vec<String> {
            let l = tag.replace_all(&link.replace_all(l, "$1"), " ").to_string();
            l.split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| w.len() > 1)
                .map(singular)
                .collect()
        };
        let lines: Vec<&str> = text.lines().take(80).collect();
        let title = lines
            .iter()
            .find(|l| {
                let t = l.trim_start();
                (t.starts_with("# ") || t.starts_with("<h1")) && !words(t).is_empty()
            })
            .map(|l| words(l))
            .unwrap_or_default();
        MainHints {
            readme: lines.iter().flat_map(|l| words(l)).collect(),
            title,
        }
    }
}

/// Milestone 496 (tentative number): how much a collection looks like the item that the app is
/// about, for the trial write: the routes under it (an app's main item has the most), the
/// README's head that names it (+15), a collection named like the app (+5), a collection at
/// the top of the API (+3), and its create's fields (up to +4). An account's, an
/// administrator's, a part's or a file's collection (users, groups, labels, comments, uploads)
/// loses 15. `col` is the collection's path, `routes` the operations under it.
pub fn main_score(h: &MainHints, col: &str, routes: usize, fields: usize) -> i64 {
    let parts: Vec<&str> = col
        .split('/')
        .filter(|p| !p.is_empty() && !p.starts_with('{') && !p.starts_with(':'))
        .filter(|p| {
            let l = p.to_ascii_lowercase();
            !(l == "api"
                || l == "rest"
                || l.len() <= 3
                    && l.starts_with('v')
                    && l.len() > 1
                    && l[1..].bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    let Some(last) = parts.last() else {
        return routes as i64;
    };
    let word = singular(last);
    let mut s = routes as i64 + (fields.min(8) / 2) as i64;
    if h.readme.contains(&word) {
        s += 15;
    }
    if h.title.contains(&word) {
        s += 5;
    }
    if parts.len() == 1 {
        s += 3;
    }
    if NOT_MAIN.contains(&word.as_str()) {
        s -= 15;
    }
    s
}

/// The operations of a description under a collection's path (the path itself and every path
/// below it).
fn ops_under(paths: &Map<String, Value>, col: &str) -> usize {
    paths
        .iter()
        .filter(|(p, _)| *p == col || p.starts_with(&format!("{col}/")))
        .map(|(_, o)| {
            o.as_object()
                .map(|m| {
                    m.keys()
                        .filter(|k| {
                            matches!(
                                k.as_str(),
                                "get" | "post" | "put" | "patch" | "delete" | "head"
                            )
                        })
                        .count()
                })
                .unwrap_or(0)
        })
        .sum()
}

/// A path's part that is a parameter (`{id}`, or `:id` in a route of the code).
fn is_param(part: &str) -> bool {
    (part.starts_with('{') && part.ends_with('}')) || part.starts_with(':')
}

/// A path with each parameter as `{}`: the same route whatever its parameters' names
/// (`/projects/{id}/views` and `/projects/{project}/views`).
fn path_shape(p: &str) -> String {
    p.split('/')
        .map(|x| if is_param(x) { "{}" } else { x })
        .collect::<Vec<_>>()
        .join("/")
}

/// The name that a `keep` line gives an item of the collection `col`: its last word in the
/// singular, letters and digits only (`/projects/{id}/views` → `view`), with a number after it
/// when another kept item or the plan's own names (`{id}`, `{v}`, `{sid}`) have it.
fn kept_name(col: &str, taken: &[String]) -> Option<String> {
    let last = col
        .trim_end_matches('/')
        .rsplit('/')
        .find(|s| !s.is_empty() && !is_param(s))?;
    let word: String = singular(last)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if word.is_empty() {
        return None;
    }
    let free =
        |n: &str| !matches!(n, "id" | "v" | "sid" | "ref" | "jid") && !taken.iter().any(|t| t == n);
    std::iter::once(word.clone())
        .chain((2..10).map(|i| format!("{word}{i}")))
        .find(|n| free(n))
}

/// A field's name that names another item by its id (`project_id`, `spaceId`, `boardID`): the
/// item's word in the singular (`project`), or None.
fn reference_word(k: &str) -> Option<String> {
    let stem = k
        .strip_suffix("_id")
        .or_else(|| k.strip_suffix("-id"))
        .or_else(|| k.strip_suffix("Id"))
        .or_else(|| k.strip_suffix("ID"))?;
    let w = singular(stem);
    (!w.is_empty()).then_some(w)
}

/// The create of a collection: its `POST`, else its `PUT`, whose body holds the item's value
/// `{v}`: (the method, the operation, the body).
fn create_of<'a>(
    spec: &Value,
    paths: &'a Map<String, Value>,
    col: &str,
) -> Option<(&'static str, &'a Value, Value)> {
    ["post", "put"].into_iter().find_map(|verb| {
        let op = paths.get(col)?.get(verb)?;
        let body = json_body(spec, op).unwrap_or(Value::Object(Map::new()));
        body.to_string().contains("{v}").then_some((
            if verb == "post" { "POST" } else { "PUT" },
            op,
            body,
        ))
    })
}

/// The field of a create's answer that holds the new item's id: the one that the read's
/// parameter names (PhotoPrism's `{uid}` is the album's `UID`), else the answer's id.
fn created_id(spec: &Value, op: &Value, param: Option<&str>) -> String {
    let named = param.and_then(|p| {
        let want = p.trim_matches(['{', '}', ':']);
        answer_schema(spec, op).and_then(|sch| {
            props_of(spec, sch)
                .into_iter()
                .map(|(k, _)| k)
                .find(|k| k.eq_ignore_ascii_case(want))
                .cloned()
        })
    });
    named
        .or_else(|| answer_id(spec, op))
        .or_else(|| param.and_then(|p| answer_key_of(spec, op, p)))
        .unwrap_or_else(|| "id".into())
}

/// Milestone 552 (tentative number): the field of a create's answer without an id that holds
/// the key which the read's parameter takes: a field whose name ends the parameter's name
/// (Dagu's `POST /dags` answers `{"name": ...}`, and its read is `GET /dags/{fileName}`), else the
/// answer's only text field. Before, the plan read `id`, which the answer lacks, so the trial
/// write went again with the same name, and Dagu answered 409 `already_exists` (bug campaign Y).
fn answer_key_of(spec: &Value, op: &Value, param: &str) -> Option<String> {
    let want = param
        .trim_matches(['{', '}', ':'])
        .to_ascii_lowercase()
        .replace(['_', '-'], "");
    let props = props_of(spec, answer_schema(spec, op)?);
    let text: Vec<&String> = props
        .iter()
        .filter(|(_, v)| v.get("type").and_then(Value::as_str) == Some("string"))
        .map(|(k, _)| *k)
        .collect();
    text.iter()
        .find(|k| {
            let k = k.to_ascii_lowercase().replace(['_', '-'], "");
            k.len() >= 3 && (want.ends_with(&k) || k.ends_with(&want))
        })
        .or_else(|| (props.len() == 1 && text.len() == 1).then(|| &text[0]))
        .map(|k| (*k).clone())
}

/// Milestone 501 (tentative number): a create's body whose required field names another item
/// by its id (`project_id`) takes the id that a `keep` line holds: an item that the plan makes
/// already (a parent of the path), else one that a `setup` line makes first through the create
/// of the collection of that word at the top of the API. Adds those lines to `lines` and their
/// names to `kept`, and returns the body's text. A field that no collection makes keeps its
/// value.
fn body_with_refs(
    spec: &Value,
    base: &str,
    paths: &Map<String, Value>,
    body: &Value,
    lines: &mut Vec<String>,
    kept: &mut Vec<String>,
) -> String {
    let Some(o) = body.as_object() else {
        return body.to_string();
    };
    let mut o = o.clone();
    let mut raw: Vec<String> = Vec::new();
    let mut names: Vec<&String> = paths.keys().collect();
    names.sort();
    for (k, v) in o.iter_mut() {
        let Some(word) = reference_word(k) else {
            continue;
        };
        if k.eq_ignore_ascii_case("id") {
            continue;
        }
        let var = match kept
            .iter()
            .find(|x| x.trim_end_matches(char::is_numeric) == word)
        {
            Some(x) => x.clone(),
            None => {
                let Some(col) = names.iter().find(|c| {
                    !c.contains('{')
                        && c.rsplit('/').next().is_some_and(|l| singular(l) == word)
                        && create_of(spec, paths, c).is_some()
                }) else {
                    continue;
                };
                let (verb, op, pbody) = create_of(spec, paths, col).expect("checked above");
                let Some(var) = kept_name(col, kept) else {
                    continue;
                };
                let item = names
                    .iter()
                    .find_map(|p| {
                        p.strip_prefix(col.as_str())
                            .and_then(|r| r.strip_prefix('/'))
                            .filter(|r| is_param(r))
                    })
                    .map(str::to_string);
                lines.push(format!("  setup {verb} {base}{col} {pbody}"));
                lines.push(format!(
                    "  keep {var} {}",
                    created_id(spec, op, item.as_deref())
                ));
                kept.push(var.clone());
                var
            }
        };
        if v.is_number() {
            // a number's id goes in without quotes
            *v = Value::String(format!("@hydo-raw:{var}@"));
            raw.push(var);
        } else {
            *v = Value::String(format!("{{{var}}}"));
        }
    }
    let mut text = Value::Object(o).to_string();
    for var in raw {
        text = text.replace(&format!("\"@hydo-raw:{var}@\""), &format!("{{{var}}}"));
    }
    text
}

/// Milestone 501 (tentative number): the trial write of an item that is made under another
/// item's path (Vikunja's `PUT /projects/{id}/tasks`): each item that a parameter of the path
/// names (one or two) is made first by a `setup` line through its own collection's create, and
/// `keep` gives its id to the path. The item is read back under the same path
/// (`.../tasks/{x}`), else at a collection of the same word at the top of the API
/// (`GET /tasks/{id}`). Its score is [`main_score`] of its path, with the routes of that
/// collection at the top; when the README's head names the item, it ranks above the item that
/// holds it, as tasks are what a to-do app's projects hold. Returns the score, the lines and
/// why.
fn nested_create(
    spec: &Value,
    base: &str,
    paths: &Map<String, Value>,
    hints: &MainHints,
    p: &str,
    verb: &str,
) -> Option<(i64, Vec<String>, String)> {
    let parts: Vec<&str> = p.split('/').collect();
    let last = *parts.last()?;
    if last.is_empty() || is_param(last) {
        return None;
    }
    let params: Vec<usize> = (0..parts.len()).filter(|i| is_param(parts[*i])).collect();
    if params.is_empty()
        || params.len() > 2
        || params.iter().any(|i| *i < 2 || is_param(parts[i - 1]))
    {
        return None;
    }
    let ops = paths.get(p)?;
    let op = ops.get(verb)?;
    // a PUT beside a POST of the same path is an update
    if verb == "put" && ops.get("post").is_some() {
        return None;
    }
    let body = json_body(spec, op).unwrap_or(Value::Object(Map::new()));
    if !body.to_string().contains("{v}") {
        return None;
    }
    let word = singular(last);
    let mut names: Vec<&String> = paths.keys().collect();
    names.sort_by_key(|k| (k.len(), (*k).clone()));
    let gets = |k: &&String| paths[*k].get("get").is_some();
    // the read of one item: under the same path, else at the top of the API
    let shape = path_shape(p);
    let nested_read = names.iter().copied().filter(gets).find(|k| {
        k.rsplit_once('/')
            .is_some_and(|(c, l)| is_param(l) && path_shape(c) == shape)
    });
    let top_read = names.iter().copied().filter(gets).find(|k| {
        k.rsplit_once('/').is_some_and(|(c, l)| {
            is_param(l)
                && !c.is_empty()
                && !c.contains('{')
                && c.rsplit('/').next().is_some_and(|x| singular(x) == word)
        })
    });
    let read = nested_read.or(top_read)?;
    let read_param = read.rsplit('/').next().unwrap_or("");
    // the parents, in the path's order
    let mut lines: Vec<String> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    let mut fill: Vec<(String, String)> = Vec::new();
    let filled = |t: &str, fill: &[(String, String)]| -> String {
        let mut s = t.to_string();
        for (a, b) in fill {
            s = s.replace(a.as_str(), &format!("{{{b}}}"));
        }
        s
    };
    let mut made: Vec<String> = Vec::new();
    let mut parent_score = None;
    for &i in &params {
        // the parent's own path, whatever the names of its parameters
        let shape = path_shape(&parts[..i].join("/"));
        let col = paths.keys().find(|k| path_shape(k) == shape)?.clone();
        let (pverb, pop, pbody) = create_of(spec, paths, &col)?;
        let var = kept_name(&col, &kept)?;
        let id = created_id(spec, pop, Some(parts[i]));
        let ptext = body_with_refs(spec, base, paths, &pbody, &mut lines, &mut kept);
        // the parent's parameters take the names of the item's path
        let mut ppath: Vec<&str> = col.split('/').collect();
        ppath.truncate(i);
        for (j, x) in ppath.iter_mut().enumerate() {
            if is_param(x) {
                *x = parts[j];
            }
        }
        lines.push(format!(
            "  setup {pverb} {base}{} {ptext}",
            filled(&ppath.join("/"), &fill)
        ));
        lines.push(format!("  keep {var} {id}"));
        kept.push(var.clone());
        fill.push((parts[i].to_string(), var));
        made.push(col.clone());
        let pfields = pbody.as_object().map(|o| o.len()).unwrap_or(0);
        parent_score = Some(main_score(hints, &col, ops_under(paths, &col), pfields));
    }
    let text = body_with_refs(spec, base, paths, &body, &mut lines, &mut kept);
    let upper = verb.to_ascii_uppercase();
    lines.push(format!("  write {upper} {base}{} {text}", filled(p, &fill)));
    lines.push(format!(
        "  sid json {}",
        created_id(spec, op, Some(read_param))
    ));
    let rpath = match (nested_read, read.rsplit_once('/')) {
        // the item's own path, with its parents' kept names
        (Some(_), _) => format!("{}/{{sid}}", filled(p, &fill)),
        (None, Some((c, _))) => format!("{c}/{{sid}}"),
        _ => return None,
    };
    lines.push(format!("  read {base}{rpath}"));
    lines.extend(
        openapi_ops(spec, base, paths, p)
            .into_iter()
            .map(|l| filled(&l, &fill)),
    );
    // the routes of the item: under its path, and of its collection at the top of the API
    let mut routes = ops_under(paths, p);
    if nested_read.is_none() {
        if let Some((c, _)) = read.rsplit_once('/') {
            routes += ops_under(paths, c);
        }
    }
    let fields = body.as_object().map(|o| o.len()).unwrap_or(0);
    let mut score = main_score(hints, p, routes, fields);
    if hints.names(&word) {
        if let Some(ps) = parent_score {
            score = score.max(ps + 1);
        }
    }
    let why = format!(
        "the OpenAPI description's {upper} {p} and GET {read}, in {} that setup lines make",
        made.join(" and ")
    );
    Some((score, lines, why))
}

/// One HTTP resource read from an OpenAPI description: the lines under `resource ... http`,
/// without the README's hints (the tests' descriptions).
#[cfg(test)]
pub fn from_openapi(spec: &Value) -> Option<(Vec<String>, String)> {
    from_openapi_for(spec, &MainHints::default())
}

/// [`from_openapi`], with the collection that the app is about first ([`main_score`]).
pub fn from_openapi_for(spec: &Value, hints: &MainHints) -> Option<(Vec<String>, String)> {
    let paths = spec.get("paths")?.as_object()?;
    let base = spec
        .get("servers")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.get("url"))
        .and_then(Value::as_str)
        .map(|u| {
            // a URL's path part only: https://api.x/v1 -> /v1
            let p = u
                .split("://")
                .nth(1)
                .map(|r| r.find('/').map(|k| &r[k..]).unwrap_or(""))
                .unwrap_or(u);
            p.trim_end_matches('/').to_string()
        })
        .unwrap_or_default();
    // Milestone 429: a parent whose count of children the API exposes comes first, because
    // its writes and patches can break the count (Mattermost's finding in its generic form)
    if let Some(found) = openapi_counted(spec, &base, paths) {
        return Some(found);
    }
    let mut names: Vec<&String> = paths.keys().collect();
    names.sort();
    // a path ending in one parameter, with a GET: the read by id
    let item_of = |p: &str| -> Option<(String, String)> {
        let (col, last) = p.rsplit_once('/')?;
        if last.starts_with('{') && last.ends_with('}') && !col.contains('{') {
            Some((col.to_string(), last.to_string()))
        } else {
            None
        }
    };
    // 1. POST <col> and GET <col>/{x}: the system names the item. Milestone 479 (tentative
    // number): before a PUT of an id that the client chooses, which is most often an update of
    // an item that the system made (PhotoPrism's `PUT /api/v1/faces/{id}` of faces that its
    // detector makes). Milestone 493 (tentative number): then a PUT of the collection, an API
    // whose PUT makes an item and whose POST updates one (Vikunja's `PUT /labels`). Milestone
    // 496 (tentative number): of these, the collection that looks most like the item that the
    // app is about ([`main_score`]; Metabase's dashboards, not the first in the alphabet); a POST
    // before a PUT of the same score, then the alphabet
    let mut best: Option<(i64, Vec<String>, String)> = None;
    for (verb, p) in ["post", "put"]
        .iter()
        .flat_map(|v| names.iter().map(move |p| (*v, p)))
    {
        let Some((col, param)) = item_of(p) else {
            continue;
        };
        let (Some(post), Some(_)) = (
            paths.get(&col).and_then(|o| o.get(verb)),
            paths[*p].get("get"),
        ) else {
            continue;
        };
        let upper = verb.to_ascii_uppercase();
        let body = json_body(spec, post).unwrap_or(Value::Object(Map::new()));
        // Milestone 493 (tentative number): a body without the item's value `{v}` gives an item
        // that the read cannot know (Vikunja's `PUT /filters` with an empty schema, which it
        // refused); another collection comes first
        if !body.to_string().contains("{v}") {
            continue;
        }
        // Milestone 479 (tentative number): the answer's field that the read's parameter names
        // (PhotoPrism's `{uid}` is the album's `UID`; its `ID` is a number that the read does
        // not take), else the answer's id
        let named = answer_schema(spec, post).and_then(|sch| {
            let want = param.trim_matches(['{', '}']);
            props_of(spec, sch)
                .into_iter()
                .map(|(k, _)| k)
                .find(|k| k.eq_ignore_ascii_case(want))
                .cloned()
        });
        let id = named
            .or_else(|| answer_id(spec, post))
            .or_else(|| answer_key_of(spec, post, &param))
            .unwrap_or_else(|| "id".into());
        // Milestone 501 (tentative number): a required field that names another item gets
        // that item from a setup line first
        let mut lines = Vec::new();
        let text = body_with_refs(spec, &base, paths, &body, &mut lines, &mut Vec::new());
        lines.extend([
            format!("  write {upper} {base}{col} {text}"),
            format!("  sid json {id}"),
            format!("  read {base}{col}/{{sid}}"),
        ]);
        lines.extend(openapi_ops(spec, &base, paths, &col));
        let fields = body.as_object().map(|o| o.len()).unwrap_or(0);
        let score = main_score(hints, &col, ops_under(paths, &col), fields);
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((
                score,
                lines,
                format!("the OpenAPI description's {upper} {col} and GET {p}"),
            ));
        }
    }
    // Milestone 501 (tentative number): an item that is made under another item's path
    // (Vikunja's `PUT /projects/{id}/tasks`), with the items that its path and its body name
    // made first; of the same score, the collection at the top of the API stays first
    for (verb, p) in ["post", "put"]
        .iter()
        .flat_map(|v| names.iter().map(move |p| (*v, p)))
    {
        let Some((score, lines, why)) = nested_create(spec, &base, paths, hints, p, verb) else {
            continue;
        };
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, lines, why));
        }
    }
    if let Some((_, lines, why)) = best {
        return Some((lines, why));
    }
    // 2. PUT <col>/{x} with GET: the client names the item (a key-value API)
    for p in &names {
        let Some((col, param)) = item_of(p) else {
            continue;
        };
        let ops = &paths[*p];
        // Milestone 479 (tentative number): a PUT with an id that the client chooses makes the
        // item only where no POST of the collection does; beside such a POST it is an update of
        // an item that exists (PhotoPrism's `PUT /api/v1/albums/{uid}` got 404 for a new id)
        if paths
            .get(&col)
            .and_then(|o| o.get("post").or_else(|| o.get("put")))
            .is_some()
        {
            continue;
        }
        if let (Some(put), Some(_)) = (ops.get("put"), ops.get("get")) {
            let body = json_body(spec, put).unwrap_or(Value::Object(Map::new()));
            let mut lines = vec![
                format!("  write PUT {base}{col}/{{id}} {body}"),
                "  sid client".into(),
                format!("  read {base}{col}/{{id}}"),
            ];
            lines.extend(openapi_ops(spec, &base, paths, &col));
            return Some((
                lines,
                format!("the OpenAPI description's PUT {p} and GET {p} ({param})"),
            ));
        }
    }
    None
}

/// A resource guessed from the write routes: a POST route of class `data` without a parameter.
/// One resource of the plan: its lines and why the generator chose them.
pub type PlanResource = (Vec<String>, String);

/// The sign-in of the first Strapi administrator, whom `init` registers (Milestone 432,
/// tentative number).
const STRAPI_ADMIN: &str = "{\"email\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-1\"}";

/// Milestone 432 (tentative number): a Strapi app (`@strapi/strapi` in the repository's
/// `package.json`) makes its REST routes at its start from its content types
/// (`src/api/<api>/content-types/<type>/schema.json`), so the route scan finds none. The plan
/// writes the first collection type through the admin's content manager, signed in as the first
/// administrator, whom `init` registers, and uploads files through the admin's upload route
/// (the local provider writes them under `public/uploads`), read back as their bytes. Returns
/// the resources' lines and why, and the content type's name.
pub fn from_strapi(top: &Path) -> Option<(Vec<PlanResource>, String)> {
    let pkg = std::fs::read_to_string(top.join("package.json")).ok()?;
    if !pkg.contains("\"@strapi/strapi\"") {
        return None;
    }
    let mut schemas: Vec<PathBuf> = Vec::new();
    let apis = top.join("src/api");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&apis)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for a in dirs {
        let mut cts: Vec<PathBuf> = std::fs::read_dir(a.join("content-types"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("schema.json"))
            .filter(|p| p.is_file())
            .collect();
        cts.sort();
        schemas.extend(cts);
    }
    let (uid, fields) = schemas.iter().find_map(|p| {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
        if v["kind"].as_str() != Some("collectionType") {
            return None;
        }
        let ty = p.parent()?.file_name()?.to_str()?.to_string();
        let api = p
            .parent()?
            .parent()?
            .parent()?
            .file_name()?
            .to_str()?
            .to_string();
        let mut fields: Vec<String> = Vec::new();
        for (k, a) in v["attributes"].as_object()? {
            let req = a["required"].as_bool() == Some(true);
            let val = match a["type"].as_str().unwrap_or("") {
                "string" | "text" | "richtext" | "uid" => "\"{v}\"".to_string(),
                "email" => "\"{v}@example.com\"".to_string(),
                "enumeration" => format!("{}", a["enum"].get(0).cloned().unwrap_or(Value::Null)),
                "integer" | "biginteger" | "decimal" | "float" if req => "1".into(),
                "boolean" if req => "false".into(),
                "date" if req => "\"2024-01-01\"".into(),
                "datetime" if req => "\"2024-01-01T00:00:00.000Z\"".into(),
                _ => continue,
            };
            fields.push(format!("\"{k}\":{val}"));
        }
        (!fields.is_empty()).then(|| (format!("api::{api}.{ty}"), fields))
    })?;
    let cm = format!("/content-manager/collection-types/{uid}");
    let register = "  setup POST /admin/register-admin {\"email\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-1\",\"firstname\":\"hydo\",\"lastname\":\"drive\"}".to_string();
    let login = format!("  login POST /admin/login {STRAPI_ADMIN}");
    let content = (
        vec![
            register,
            login.clone(),
            "  token json data.token".into(),
            format!("  write POST {cm} {{{}}}", fields.join(",")),
            "  sid json data.documentId".into(),
            format!("  read {cm}/{{sid}}"),
        ],
        format!("Strapi: entries of its content type {uid}, written through the admin's content manager by the first administrator, whom init registers"),
    );
    let uploads = (
        vec![
            login,
            "  token json data.token".into(),
            "  write POST /upload multipart files=@{id}.txt".into(),
            "  sid json 0.url".into(),
            "  read {sid}".into(),
            "  expect file".into(),
        ],
        "Strapi: files uploaded through the admin's upload route, read back from /uploads as their bytes".into(),
    );
    Some((vec![content, uploads], uid))
}

/// Milestone 432 (tentative number): Mastodon allows only the hosts of `LOCAL_DOMAIN`,
/// `WEB_DOMAIN` and `ALTERNATE_DOMAINS` (`config/initializers/1_hosts.rb`), and hydo-drive names
/// the service's address in its `Host` header. The web service's `env:` gets its address in
/// `ALTERNATE_DOMAINS`. None when the service or its `env:` is not there.
pub fn mastodon_host(text: &str, svc: &str, addr: &str) -> Option<String> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len();
    let end = text[start..]
        .find("\n  - name: ")
        .map(|i| start + i)
        .unwrap_or(text.len());
    // the block from the newline of its `- name:` line
    let start = start - 1;
    let at = start + text[start..end].find("\n    env:\n")? + "\n    env:\n".len();
    let line = format!("      ALTERNATE_DOMAINS: \"{addr}\"   # hydo onboard --auto: Mastodon refuses a request whose Host it does not know, and hydo-drive sends the service's address\n");
    if let Some(i) = text[start..end].find("\n      ALTERNATE_DOMAINS: \"") {
        let v = start + i + "\n      ALTERNATE_DOMAINS: \"".len();
        let mut out = text.to_string();
        out.insert_str(v, &format!("{addr},"));
        return Some(out);
    }
    let mut out = text.to_string();
    out.insert_str(at, &line);
    Some(out)
}

/// Milestone 432 (tentative number): Strapi's uploads folder, which the import copies into the
/// read-only root as a bind mount of the repository (`./public/uploads`), becomes a volume on the
/// data disk, as a Docker volume keeps the uploads. None when the service has no such mount.
pub fn uploads_volume(text: &str, svc: &str) -> Option<String> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len();
    let end = text[start..]
        .find("\n  - name: ")
        .map(|i| start + i)
        .unwrap_or(text.len());
    let block = &text[start..end];
    let (li, line) = block
        .match_indices("      - {src: /etc/hydo/compose/bind/")
        .find_map(|(i, _)| {
            let l = &block[i..i + block[i..].find('\n').unwrap_or(block.len() - i)];
            l.contains("/public/uploads}").then_some((i, l))
        })?;
    let dst = line.split("dst: ").nth(1)?.trim_end_matches('}').trim();
    let vol = format!("vol/{svc}-uploads");
    let new_line = format!("      - {{src: /data/{vol}, dst: {dst}, copy_up: true}}   # hydo onboard --auto: the uploads, on the data disk as a volume keeps them");
    let mut out = format!(
        "{}{new_line}{}",
        &text[..start + li],
        &text[start + li + line.len()..]
    );
    let di = out.find("\ndata:\n")?;
    let dl = di + out[di..].find("\n  dirs: [")? + "\n  dirs: [".len();
    let close = dl + out[dl..].find(']')?;
    let list = out[dl..close].trim().to_string();
    let new_list = if list.is_empty() {
        vol
    } else {
        format!("{list}, {vol}")
    };
    out.replace_range(dl..close, &new_list);
    Some(out)
}

/// The fields that hold a text, besides a controller's first permitted parameter.
const TEXT_FIELDS: &[&str] = &[
    "name",
    "title",
    "body",
    "content",
    "text",
    "description",
    "value",
    "status",
    "note",
    "message",
    "comment",
    "label",
    "summary",
];

/// Milestone 432 (tentative number): a JSON body from the parameters that a Rails controller
/// permits: `params.permit(:status, ...)` gives `{"status":"{v}"}`, and
/// `params.require(:post).permit(:title, :body)` gives `{"post":{"title":"{v}","body":"{v}"}}`.
/// The first permitted name and the names of [`TEXT_FIELDS`] hold the value; ids, lists and
/// nested parameters are left out.
pub fn rails_body(controller: &str) -> Option<String> {
    let at = controller.find(".permit(")?;
    let before = &controller[..at];
    let wrap = before
        .rsplit("params")
        .next()
        .and_then(|x| x.strip_prefix(".require(:"))
        .map(|x| x.trim_end_matches(')').to_string())
        .filter(|x| x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    let args = &controller[at + ".permit(".len()..];
    let mut names: Vec<String> = Vec::new();
    let mut depth = 0;
    for part in args.split(',') {
        let p = part.trim();
        if depth == 0 {
            if let Some(n) = p.strip_prefix(':') {
                let n: String = n
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !n.is_empty() {
                    names.push(n);
                }
            }
        }
        depth += p.matches(['[', '{', '(']).count() as i32;
        depth -= p.matches([']', '}', ')']).count() as i32;
        if depth < 0 {
            break;
        }
    }
    let first = names.first()?.clone();
    let fields: Vec<String> = names
        .iter()
        .filter(|n| **n == first || (TEXT_FIELDS.contains(&n.as_str()) && !n.ends_with("_id")))
        .map(|n| format!("\"{n}\":\"{{v}}\""))
        .collect();
    let inner = format!("{{{}}}", fields.join(","));
    Some(match wrap {
        Some(w) => format!("{{\"{w}\":{inner}}}"),
        None => inner,
    })
}

/// Milestone 479 (tentative number): verbs of a route that removes or ends something, which a
/// trial write must not be (Docmost's first data route was `POST /attachments/delete`).
pub(crate) const REMOVE_WORDS: &[&str] = &[
    "delete",
    "remove",
    "destroy",
    "clear",
    "purge",
    "archive",
    "unarchive",
    "disable",
    "revoke",
    "unlink",
    "detach",
    "logout",
    "reset",
    "restore",
    "cancel",
    "close",
    "leave",
    "unsubscribe",
    "unshare",
    "trash",
    "erase",
    "drop",
    "deactivate",
    "unpublish",
    "decline",
    "reject",
];

/// Words of a route of an account's sign-in, which a trial write comes after.
pub(crate) const ACCOUNT_WORDS: &[&str] = &[
    "auth", "login", "logout", "verify", "session", "sessions", "token", "password", "register",
    "signup", "signin", "oauth", "account", "otp", "mfa", "2fa",
];

/// Verbs of a route that makes something: a trial write's first choice.
pub(crate) const CREATE_WORDS: &[&str] = &[
    "create", "add", "new", "insert", "save", "upload", "store", "make", "append", "post",
    "publish", "submit", "send", "write",
];

fn from_routes(top: &Path, w: &crate::writescan::Writes) -> Option<(Vec<String>, String)> {
    let cands: Vec<&crate::writescan::Route> = w
        .routes
        .iter()
        .filter(|r| {
            r.method == "POST"
                && r.class == "data"
                && !r.path.contains('{')
                && !r.path.contains("/:")
                && r.path.starts_with('/')
        })
        .collect();
    // Milestone 479 (tentative number): in the scan's order, a route that says that it makes
    // something first, then one that says nothing of removing
    let said = |r: &crate::writescan::Route, list: &[&str]| {
        crate::writescan::route_words(r)
            .iter()
            .any(|x| list.contains(&x.as_str()))
    };
    // and the routes of an account's sign-in after the data (Umami's `POST /api/auth/verify`,
    // which the scan's classes call data)
    // (the path's words only: a NestJS handler's parameters name `@AuthUser()` on every route)
    let account = |r: &crate::writescan::Route| {
        r.path
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| ACCOUNT_WORDS.contains(&w.to_ascii_lowercase().as_str()))
    };
    let data = |r: &crate::writescan::Route| !said(r, REMOVE_WORDS) && !account(r);
    // Milestone 493 (tentative number): a create whose item the API reads back, with a body
    // that its code validates
    let collections: Vec<&crate::writescan::Route> =
        cands.iter().filter(|r| data(r)).copied().collect();
    // Milestone 501 (tentative number): a create under another item's path
    // (`POST /api/boards/{id}/cards`), whose parent a setup line makes
    let nested: Vec<&crate::writescan::Route> = w
        .routes
        .iter()
        .filter(|r| {
            let parts: Vec<&str> = r.path.trim_end_matches('/').split('/').collect();
            r.method == "POST"
                && r.class == "data"
                && r.path.starts_with('/')
                && parts.iter().filter(|x| is_param(x)).count() == 1
                && parts.last().is_some_and(|l| !l.is_empty() && !is_param(l))
                && data(r)
        })
        .collect();
    if let Some(found) = collection_route(top, w, &collections, &nested) {
        return Some(found);
    }
    let r = cands
        .iter()
        .find(|r| said(r, CREATE_WORDS) && data(r))
        .or_else(|| cands.iter().find(|r| data(r)))
        .or_else(|| cands.iter().find(|r| !said(r, REMOVE_WORDS)))
        .or_else(|| cands.first())?;
    // Milestone 445 (tentative number): a route at the root (`/`, Gotify's chain before its
    // prefix was read) keeps its slash
    // Milestone 445 (tentative number): Django serves `/api/bookmarks/` and redirects the path
    // without its slash, which a POST does not follow: its routes keep the slash
    let slash = if r.source == "Django" && r.path.ends_with('/') {
        "/"
    } else {
        ""
    };
    let path = match r.path.trim_end_matches('/') {
        "" => "/",
        p => p,
    };
    // Milestone 432 (tentative number): a Rails route's body from the parameters that its
    // controller permits
    let body = r
        .handler_at
        .as_ref()
        .filter(|_| r.source == "Rails")
        .and_then(|(f, _)| std::fs::read_to_string(top.join(f)).ok())
        .and_then(|t| rails_body(&t))
        .unwrap_or_else(|| "{\"name\":\"{v}\",\"title\":\"{v}\",\"value\":\"{v}\"}".to_string());
    let lines = vec![
        format!("  write POST {path}{slash} {body}"),
        "  sid json id".into(),
        format!("  read {}/{{sid}}{slash}", path.trim_end_matches('/')),
        "  guess".into(),
    ];
    Some((
        lines,
        format!(
            "the write route POST {} ({}:{}), with a guessed body and a read at {path}/{{id}}",
            r.path, r.file, r.line
        ),
    ))
}

/// Last words of a `POST` that reads one item by the id in its body (an API whose reads are
/// POSTs: `POST /api/spaces/info {"spaceId": ...}`).
const READ_ONE_WORDS: &[&str] = &[
    "info", "get", "read", "show", "view", "detail", "details", "find", "fetch", "one", "byid",
    "by-id",
];

/// Milestone 493 (tentative number): the trial write of a collection whose item the API reads
/// back: a `POST <path>` beside a route of `<path>/{x}` (for a Next.js route file, one that
/// exports `GET`), or a `POST <col>/create` beside a `POST <col>/info` that reads one item by
/// the id in its body. The body comes from the code that validates it (a NestJS class, a zod
/// object). Milestone 496 (tentative number): of these, the collection that looks most like
/// the item that the app is about ([`main_score`]: Docmost's pages, not its groups), a route
/// whose words say that it makes an item first among equals, then the scan's order. A required
/// field that names another item's id (`spaceId`) takes the id of an item that a `setup` line
/// makes first, through that item's own create route, and `keep`.
fn collection_route(
    top: &Path,
    w: &crate::writescan::Writes,
    cands: &[&crate::writescan::Route],
    nested: &[&crate::writescan::Route],
) -> Option<(Vec<String>, String)> {
    let hints = MainHints::of(top);
    let mut best: Option<(i64, u8, Vec<String>, String)> = None;
    for r in cands {
        let Some(found) = readable_create(top, w, r) else {
            continue;
        };
        let (path, item_read, fields) = found;
        let col = collection_of(path);
        let last = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        let creates = CREATE_WORDS.contains(&last.as_str())
            || crate::writescan::route_words(r)
                .iter()
                .any(|x| CREATE_WORDS.contains(&x.as_str()));
        let rank = if creates { 0 } else { 1 };
        let routes = w
            .routes
            .iter()
            .chain(w.reads.iter())
            .filter(|x| x.path == col || x.path.starts_with(&format!("{col}/")))
            .count();
        let score = main_score(&hints, col, routes, fields.len());
        if best
            .as_ref()
            .is_some_and(|b| b.0 > score || (b.0 == score && b.1 <= rank))
        {
            continue;
        }
        // the body, with the items that its references name made first
        let mut setup: Vec<String> = Vec::new();
        let mut refs: Vec<(String, String)> = Vec::new();
        let mut made: Vec<String> = Vec::new();
        for f in crate::bodyscan::references(&fields) {
            let Some((lines, var, parent)) = parent_setup(top, cands, r, &f) else {
                refs.clear();
                break;
            };
            setup.extend(lines);
            made.push(parent);
            refs.push((f, var));
        }
        let Some(body) = crate::bodyscan::item_body_with(&fields, &refs) else {
            continue;
        };
        let mut lines = setup;
        lines.push(format!("  write POST {path} {body}"));
        lines.push("  sid json id".into());
        let mut why = match item_read {
            ItemRead::Rest(i) => {
                lines.push(format!("  read {path}/{{sid}}"));
                format!(
                    "the write route POST {path} ({}:{}) with its body from the code, read back at {i}",
                    r.file, r.line
                )
            }
            ItemRead::Rpc(q, rbody) => {
                lines.push(format!("  read POST {q} {rbody}"));
                format!(
                    "the write route POST {path} ({}:{}) with its body from the code, read back by POST {q}",
                    r.file, r.line
                )
            }
        };
        if !made.is_empty() {
            why.push_str(&format!(
                ", in {} that a setup line makes",
                made.join(" and ")
            ));
        }
        best = Some((score, rank, lines, why));
    }
    // Milestone 501 (tentative number): an item made under another item's path; of the same
    // score, a collection at the top stays first
    for r in nested {
        let Some((score, lines, why)) = nested_route(top, w, cands, &hints, r) else {
            continue;
        };
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, 1, lines, why));
        }
    }
    best.map(|(_, _, l, w)| (l, w))
}

/// Milestone 501 (tentative number): the trial write of a route of the scan that makes an item
/// under another item's path (`POST /api/boards/{boardId}/cards`): the parent is made first by
/// a `setup` line through its own create route (a collection of `cands` at the path before the
/// parameter, with a body from its code that names no other item), and `keep` gives its id to
/// the path. The item is read back under the same path (`.../cards/{id}`), else at a route of
/// the same word without a parameter before it (`/api/cards/{id}`). It is scored as
/// [`nested_create`] scores a description's. Returns the score, the lines and why.
fn nested_route(
    top: &Path,
    w: &crate::writescan::Writes,
    cands: &[&crate::writescan::Route],
    hints: &MainHints,
    r: &crate::writescan::Route,
) -> Option<(i64, Vec<String>, String)> {
    let path = r.path.trim_end_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    let pi = parts.iter().position(|x| is_param(x))?;
    if pi < 2 {
        return None;
    }
    let word = singular(parts.last()?);
    let parent_col = parts[..pi].join("/");
    let parent = cands
        .iter()
        .find(|p| collection_of(p.path.trim_end_matches('/')) == parent_col)?;
    let pfields = crate::bodyscan::route_fields(top, parent)?;
    if !crate::bodyscan::references(&pfields).is_empty() {
        return None;
    }
    let pbody = crate::bodyscan::item_body(&pfields)?;
    let fields = crate::bodyscan::route_fields(top, r)?;
    if !crate::bodyscan::references(&fields).is_empty() {
        return None;
    }
    let body = crate::bodyscan::item_body(&fields)?;
    let var = kept_name(&parent_col, &[])?;
    let token = format!("{{{var}}}");
    let filled = |t: &str| -> String {
        t.split('/')
            .map(|x| if is_param(x) { token.as_str() } else { x })
            .collect::<Vec<_>>()
            .join("/")
    };
    // the read of one item, among the routes that the scan found
    let shape = path_shape(path);
    let all = || w.routes.iter().chain(w.reads.iter());
    let nested_read = all().find(|x| {
        x.path
            .trim_end_matches('/')
            .rsplit_once('/')
            .is_some_and(|(c, l)| is_param(l) && path_shape(c) == shape)
    });
    let top_read = all().find(|x| {
        x.path
            .trim_end_matches('/')
            .rsplit_once('/')
            .is_some_and(|(c, l)| {
                is_param(l)
                    && !c.split('/').any(is_param)
                    && c.rsplit('/').next().is_some_and(|y| singular(y) == word)
            })
    });
    let (read, routes_col) = match (nested_read, top_read) {
        (Some(_), _) => (format!("{}/{{sid}}", filled(path)), path.to_string()),
        (None, Some(t)) => {
            let c = t.path.trim_end_matches('/').rsplit_once('/')?.0.to_string();
            (format!("{c}/{{sid}}"), c)
        }
        _ => return None,
    };
    let count = |col: &str| {
        all()
            .filter(|x| x.path == col || x.path.starts_with(&format!("{col}/")))
            .count()
    };
    let mut routes = count(path);
    if routes_col != path {
        routes += count(&routes_col);
    }
    let mut score = main_score(hints, path, routes, fields.len());
    if hints.names(&word) {
        score = score.max(main_score(hints, &parent_col, count(&parent_col), pfields.len()) + 1);
    }
    let lines = vec![
        format!("  setup POST {} {pbody}", parent.path.trim_end_matches('/')),
        format!("  keep {var} id"),
        format!("  write POST {} {body}", filled(path)),
        "  sid json id".to_string(),
        format!("  read {read}"),
    ];
    let why = format!(
        "the write route POST {path} ({}:{}) with its body from the code, read back at {read}, in {parent_col} that a setup line makes",
        r.file, r.line
    );
    Some((score, lines, why))
}

/// How the API reads one item back: at `<path>/{x}`, or by a `POST` with the id in its body.
enum ItemRead {
    Rest(String),
    Rpc(String, String),
}

/// The collection's path of a create route: `/api/pages/create` → `/api/pages`, `/api/links` →
/// itself.
fn collection_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((col, l)) if CREATE_WORDS.contains(&l.to_ascii_lowercase().as_str()) => col,
        _ => path,
    }
}

/// A create route whose item the API reads back, with the fields of its body from the code:
/// (its path, the read, the fields). None without such a read or without fields.
fn readable_create<'a>(
    top: &Path,
    w: &crate::writescan::Writes,
    r: &'a crate::writescan::Route,
) -> Option<(&'a str, ItemRead, Vec<crate::bodyscan::Field>)> {
    let path = r.path.trim_end_matches('/');
    // REST: an item route `<path>/{x}`
    let item = w.routes.iter().find(|x| {
        x.path
            .strip_prefix(path)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| is_param(rest) && !rest.contains('/'))
            && (x.source != "Next.js"
                || std::fs::read_to_string(top.join(&x.file)).is_ok_and(|t| {
                    t.contains("export async function GET")
                        || t.contains("export function GET")
                        || t.contains("export const GET")
                }))
            // Milestone 503 (tentative number): a NestJS controller that reads one item
            // (`@Get(':id')`); Ghostfolio's platforms have none
            && (x.source != "NestJS"
                || std::fs::read_to_string(top.join(&x.file))
                    .is_ok_and(|t| t.contains("@Get(':") || t.contains("@Get(\":")))
    });
    // RPC: `<col>/create` and a read of one item `<col>/info`
    let rpc = path
        .rsplit_once('/')
        .filter(|(_, l)| CREATE_WORDS.contains(&l.to_ascii_lowercase().as_str()))
        .and_then(|(col, _)| {
            w.reads.iter().find(|x| {
                x.method == "POST"
                    && x.path.rsplit_once('/').is_some_and(|(c, l)| {
                        c == col && READ_ONE_WORDS.contains(&l.to_ascii_lowercase().as_str())
                    })
            })
        });
    let read = match (item, rpc) {
        (Some(i), _) => ItemRead::Rest(i.path.clone()),
        (None, Some(q)) => {
            // the read's body: its first required field that holds a text, else the usual
            // names of an item's id
            let col = collection_of(path);
            let field = crate::bodyscan::route_fields(top, q).and_then(|f| {
                f.into_iter()
                    .find(|f| {
                        f.required
                            && matches!(
                                f.kind,
                                crate::bodyscan::Kind::Str | crate::bodyscan::Kind::Uuid
                            )
                    })
                    .map(|f| f.name)
            });
            let body = match field {
                Some(f) => serde_json::json!({ f: "{sid}" }).to_string(),
                None => {
                    let one = col
                        .rsplit('/')
                        .next()
                        .unwrap_or("item")
                        .trim_end_matches('s')
                        .to_string();
                    serde_json::json!({"id": "{sid}", format!("{one}Id"): "{sid}"}).to_string()
                }
            };
            ItemRead::Rpc(q.path.clone(), body)
        }
        (None, None) => return None,
    };
    let fields = crate::bodyscan::route_fields(top, r)?;
    Some((path, read, fields))
}

/// Milestone 496 (tentative number): the item that a reference field (`spaceId`) names, made by
/// a `setup` line before the writes: the create route of its collection (`POST /api/spaces/create`
/// for `spaceId`), with a body from its code that names no other item, and `keep <name> id`.
/// Returns the lines, the kept name, and the collection's path. None when no such route is
/// there.
fn parent_setup(
    top: &Path,
    cands: &[&crate::writescan::Route],
    child: &crate::writescan::Route,
    field: &str,
) -> Option<(Vec<String>, String, String)> {
    let low = field.to_ascii_lowercase().replace(['_', '-'], "");
    let word = singular(low.strip_suffix("id").filter(|x| !x.is_empty())?);
    let parent = cands.iter().find(|p| {
        p.path != child.path
            && collection_of(p.path.trim_end_matches('/'))
                .rsplit('/')
                .next()
                .is_some_and(|l| singular(l) == word)
    })?;
    let fields = crate::bodyscan::route_fields(top, parent)?;
    if !crate::bodyscan::references(&fields).is_empty() {
        return None;
    }
    let body = crate::bodyscan::item_body(&fields)?;
    let var: String = word.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if var.is_empty() || matches!(var.as_str(), "id" | "v" | "sid" | "ref" | "jid") {
        return None;
    }
    Some((
        vec![
            format!("  setup POST {} {body}", parent.path.trim_end_matches('/')),
            format!("  keep {var} id"),
        ],
        var,
        collection_of(parent.path.trim_end_matches('/')).to_string(),
    ))
}

/// Ports of stores and brokers: a service that listens there serves a database's protocol, not
/// the project's HTTP API (Milestone 523, tentative number: Wekan's FerretDB, built on a plain
/// Debian image, listens on MongoDB's 27017).
const STORE_PORTS: &[u16] = &[
    5432, 3306, 27017, 6379, 11211, 9200, 9300, 5672, 2181, 2379, 9092, 4222, 7687, 9042, 8086,
    26257,
];

/// The names that the repository goes by: its folder's name, and the owner's and the
/// repository's names of its `origin` remote (`git@github.com:owner/repo.git`), lower case,
/// without the ones too short or too common to name an image.
pub fn repo_names(top: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |w: &str| {
        let w = w.trim_end_matches(".git").to_ascii_lowercase();
        let common = [
            "app", "src", "code", "repo", "server", "docker", "main", "web",
        ];
        if w.len() >= 3 && !common.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    };
    if let Some(n) = top
        .canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|x| x.to_string_lossy().to_string()))
    {
        add(&n);
    }
    let config = std::fs::read_to_string(top.join(".git/config")).unwrap_or_default();
    let mut origin = false;
    for l in config.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            origin = t == "[remote \"origin\"]";
            continue;
        }
        if let Some(url) = t.strip_prefix("url").map(str::trim_start) {
            if !origin || !url.starts_with('=') {
                continue;
            }
            let url = url[1..].trim().trim_end_matches('/');
            let parts: Vec<&str> = url.rsplit(['/', ':']).take(2).collect();
            for w in parts {
                add(w);
            }
        }
    }
    out
}

/// Milestone 523 (tentative number): the service that serves the project's own API among the
/// candidates (services with a port, no store's or known app's image). The import marks a
/// one-shot job (`job: true`, a migration that sleeps after its work) and a store's port too, so
/// those come last; a service whose image is named after the repository comes first. In service
/// order otherwise. Flagsmith's plan went to its migration job `migrate_db` (the server's image,
/// port 8000), Formbricks's to `spicedb_migrate` and Wekan's to its FerretDB service.
fn api_server<'a>(candidates: &[&'a Svc], names: &[String]) -> Option<&'a Svc> {
    let score = |s: &Svc| -> i32 {
        let mut v = 0;
        if s.job {
            v -= 100;
        }
        if s.port.is_some_and(|p| STORE_PORTS.contains(&p)) {
            v -= 10;
        }
        let img = s.image.to_ascii_lowercase();
        let base = image_name(&s.image);
        let named = names.iter().any(|n| {
            base == *n
                || img
                    .split(['/', ':', '@'])
                    .any(|part| part == n.as_str() || part.split(['-', '_', '.']).any(|w| w == n))
        });
        if named {
            v += 20;
        }
        v
    };
    let mut best: Option<(&Svc, i32)> = None;
    for s in candidates {
        let v = score(s);
        if best.is_none_or(|(_, b)| v > b) {
            best = Some((s, v));
        }
    }
    best.map(|(s, _)| s)
}

/// Infrastructure images that an application talks to, not the application itself: no API of
/// the project.
const INFRA: &[&str] = &[
    "postgres",
    "mysql",
    "mariadb",
    "mongo",
    "rabbitmq",
    "kafka",
    "zookeeper",
    "nginx",
    "traefik",
    "caddy",
    "minio",
    "memcached",
    "etcd",
    "elasticsearch",
    "opensearch",
    "clickhouse",
    "nats",
];

/// Whether an image is infrastructure that an app talks to (a database, a broker, a proxy, a
/// cache), not the app (Milestone 573, tentative number: the service of a recording).
pub(crate) fn infra(image: &str) -> bool {
    let n = image_name(image);
    INFRA.iter().any(|i| n.contains(i))
        || ["redis", "valkey", "keydb", "dragonfly"]
            .iter()
            .any(|i| n.contains(i))
}

/// The plan and the files for these services (with the recording of `hydo onboard --from-har`
/// or `--from-postman`, when it was given one).
pub fn generate(manifest_text: &str, top: &Path) -> Result<Generated, String> {
    generate_with(manifest_text, top, crate::traffic::current().as_ref())
}

/// [`generate`] with a recorded session of the app (Milestone 573, tentative number).
pub fn generate_with(
    manifest_text: &str,
    top: &Path,
    recording: Option<&crate::traffic::Recording>,
) -> Result<Generated, String> {
    let svcs = services(manifest_text)?;
    let mut g = Generated::default();
    let mut plan = String::from(
        "# The plan of hydo-drive, written by `hydo onboard --auto` (hydo/onboard/MANIFEST.md,\n\
         # \"A client without code\"). Each resource is a place that hydo-drive writes items to and\n\
         # reads them back from. Edit a line when the trial write of `hydo-drive init` says so.\n",
    );
    let mut res = 0;
    let mut async_http = false;
    let mut replicas_at_all = false;
    let mut sql = false;
    let mut ready: Vec<(String, String)> = Vec::new();
    let mut body = String::new();
    // Redis-compatible primaries, with their replicas
    let redis: Vec<(Svc, RedisOf)> = svcs
        .iter()
        .filter_map(|s| redis_of(s).map(|r| (s.clone(), r)))
        .collect();
    for (s, (port, ack, replica_of, why, documented)) in &redis {
        ready.push((
            s.name.clone(),
            format!("hydo-drive ready redis {}:{port}", host_of(s)),
        ));
        if let Some(p) = replica_of {
            g.said.push(format!(
                "{}: a replica of {p}, compared with it after the heal",
                s.name
            ));
            continue;
        }
        // Milestone 432 (tentative number): a store that a known web app names in its
        // environment is the app's (Mastodon's job queue): hydo-drive's SAVE after each write
        // blocked it for 15 s at a time, and the app's own writes are what the plan checks
        if let Some(app) = svcs
            .iter()
            .find(|a| webapp_of(a).is_some() && names_service(a, &s.name))
        {
            g.said.push(format!(
                "{}: no workload of its own: {} keeps its own data there, and hydo-drive drives {}",
                s.name, app.name, app.name
            ));
            continue;
        }
        let id = format!("r{res}");
        res += 1;
        body.push_str(&format!(
            "resource {id} redis {}:{port}\n  service {}\n  ack {ack}\n",
            host_of(s),
            s.name
        ));
        if let Some(d) = documented {
            body.push_str(&format!("  documented cut,power-loss {d}\n"));
        }
        for (r, (rport, _, rof, _, _)) in &redis {
            if rof.as_deref() == Some(s.name.as_str()) {
                body.push_str(&format!("  replica {}:{rport}\n", host_of(r)));
                replicas_at_all = true;
            }
        }
        g.said.push(format!("{}: resource {id}, {why}", s.name));
    }
    // NATS JetStream, S3 and Kafka: the first service of each image (a cluster's others hold
    // the stream's replicas)
    let mut seen_img: Vec<String> = Vec::new();
    let mut together: Vec<String> = Vec::new();
    for s in &svcs {
        let Some((lines, probe, why)) = broker_of(s, &svcs, top) else {
            continue;
        };
        ready.push((s.name.clone(), probe));
        let img = image_name(&s.image);
        if seen_img.contains(&img) {
            g.said
                .push(format!("{}: a member of the cluster above", s.name));
            // Milestone 427: Kafka's controllers form their quorum together, so a member
            // starts without waiting for the readiness of the one before it (the Kafka
            // example's `start_after: started`); n1 alone gave up its registration
            if why.starts_with("Kafka") {
                together.push(s.name.clone());
            }
            continue;
        }
        seen_img.push(img);
        let kind = if why.starts_with("NATS") {
            ("nats", 4222)
        } else if why.starts_with("S3") {
            ("s3", 9000)
        } else {
            ("kafka", 9092)
        };
        let port = if kind.0 == "kafka" {
            ready
                .last()
                .and_then(|(_, p)| p.rsplit(':').next())
                .and_then(|p| p.parse().ok())
                .unwrap_or(9092)
        } else {
            s.port.unwrap_or(kind.1)
        };
        let id = format!("r{res}");
        res += 1;
        body.push_str(&format!(
            "resource {id} {} {}:{port}\n  service {}\n",
            kind.0,
            host_of(s),
            s.name
        ));
        for l in lines {
            body.push_str(&l);
            body.push('\n');
        }
        g.said.push(format!("{}: resource {id}, {why}", s.name));
    }
    // a SQL database: hydo-sql's workloads (one database; `hydo sql-gen` writes the files)
    for s in &svcs {
        let Some((dialect, dsn, why)) = sql_of(s) else {
            continue;
        };
        // Milestone 429: a known web app that names this database in its environment is driven
        // through its API, which writes to the database; hydo-sql's commands beside it took
        // most of the workload's commands (Directus had 1 to 4 items in a run)
        if let Some(app) = svcs
            .iter()
            .find(|a| webapp_of(a).is_some() && names_service(a, &s.name))
        {
            g.said.push(format!(
                "{}: no workload of its own: {} writes to it through the API that hydo-drive drives",
                s.name, app.name
            ));
            continue;
        }
        if sql {
            g.said.push(format!(
                "{}: no resource (hydo-sql drives one database, the one above)",
                s.name
            ));
            continue;
        }
        let argv: Vec<String> = [
            "--dialect",
            dialect,
            "--endpoint",
            &format!("{}={dsn}", s.name),
            "--workloads",
            "set,bank",
        ]
        .iter()
        .map(|x| x.to_string())
        .collect();
        let (spec, _, _) = crate::sqlgen::parse(&argv)?;
        for (p, t, _) in spec.files() {
            g.files.push((p, t));
        }
        sql = true;
        g.said.push(format!("{}: {why}", s.name));
    }
    // Milestone 550 (tentative number): the code's API key file, read once
    let mut keyf: Option<Option<KeyFile>> = None;
    let mut key_said = false;
    // Milestone 573 (tentative number): a recorded session (`--from-har`, `--from-postman`)
    // gives the resources of the service that it went to, in place of every guess for it
    // (docs/design/traffic-workloads.md)
    let mut recorded: Option<String> = None;
    if let Some(rec) = recording {
        let found = match crate::traffic::target(rec, &svcs) {
            Ok(Some(s)) => Some(s),
            Ok(None) => {
                let candidates: Vec<&Svc> = svcs
                    .iter()
                    .filter(|s| s.port.is_some() && !infra(&s.image) && !s.job)
                    .collect();
                api_server(&candidates, &repo_names(top))
            }
            Err(e) => return Err(e),
        };
        match found {
            Some(s) => {
                let built = crate::traffic::plan_for(rec, s, res);
                // a service of the recording's lines is driven; without a resource the lines
                // name the recording, so that the generator's own sources still try the service
                let who = if built.resources > 0 {
                    s.name.clone()
                } else {
                    format!("the recording ({})", rec.label)
                };
                for l in &built.said {
                    g.said.push(format!("{who}: {l}"));
                }
                for n in &built.notes {
                    g.said.push(format!("{who}: note: {n}"));
                }
                if built.resources > 0 {
                    res += built.resources;
                    body.push_str(&built.text);
                    let port = s.port.unwrap_or(80);
                    ready.push((
                        s.name.clone(),
                        format!("hydo-drive ready http {}:{port}", host_of(s)),
                    ));
                    let addr = format!("{}:{port}", host_of(s));
                    if let Some(c) = crate::traffic::pages_check(&addr, &built.pages) {
                        g.files
                            .push(("checks/eventually_traffic_pages".into(), c));
                    }
                    recorded = Some(s.name.clone());
                } else {
                    g.said.push(format!(
                        "the recording ({}) gave no resource for {}, so the generator's own sources follow",
                        rec.label, s.name
                    ));
                }
            }
            None => g.said.push(format!(
                "the recording ({}) goes to {}, which names no service by its port or name: name it with --service <service>",
                rec.label,
                crate::traffic::main_origin(&rec.steps).unwrap_or_else(|| "no origin".into())
            )),
        }
    }
    // known HTTP APIs
    for s in &svcs {
        if recorded.as_deref() == Some(s.name.as_str()) {
            continue;
        }
        if let Some((port, lines, probe, why)) = webapp_of(s) {
            let id = format!("r{res}");
            res += 1;
            async_http |= why.starts_with("Paperless");
            body.push_str(&format!(
                "resource {id} http {}:{port}\n  service {}\n",
                host_of(s),
                s.name
            ));
            for l in lines {
                body.push_str(&l);
                body.push('\n');
            }
            ready.push((s.name.clone(), probe));
            if why.starts_with("Mastodon") {
                let domain = env_of(s, &["LOCAL_DOMAIN"]).unwrap_or("example.com");
                g.files.push((
                    "workload/first_drive_0_mastodon".into(),
                    mastodon_signup(&s.name, domain),
                ));
            }
            if why.starts_with("Linkding") {
                g.files.push((
                    "workload/first_drive_0_linkding".into(),
                    linkding_token(&s.name),
                ));
            }
            g.said.push(format!("{}: resource {id}, {why}", s.name));
            continue;
        }
        if image_name(&s.image).contains("meilisearch") {
            let port = s.port.unwrap_or(7700);
            let id = format!("r{res}");
            res += 1;
            async_http = true;
            body.push_str(&format!(
                "resource {id} http {}:{port}\n  service {}\n",
                host_of(s),
                s.name
            ));
            if let Some((_, k)) = s.env.iter().find(|(k, _)| k == "MEILI_MASTER_KEY") {
                body.push_str(&format!("  header Authorization: Bearer {k}\n"));
            }
            body.push_str(
                "  write POST /indexes/hydo/documents?primaryKey=id [{\"id\":\"{id}\",\"v\":\"{v}\"}]\n  sid client\n  read /indexes/hydo/documents/{id}\n",
            );
            ready.push((
                s.name.clone(),
                format!("hydo-drive ready http {}:{port} /health", host_of(s)),
            ));
            g.said.push(format!(
                "{}: resource {id}, Meilisearch's documents API (an addition is acknowledged when it is enqueued; the read-back waits for it)",
                s.name
            ));
        }
    }
    let driven: Vec<String> = g
        .said
        .iter()
        .map(|l| l.split(':').next().unwrap_or("").to_string())
        .collect();
    // the project's own API: the first service with a port that is no store and no known image
    // Milestone 445 (tentative number): not another service of a known web app's image (a
    // Windmill worker beside the server that the plan drives)
    let candidates: Vec<&Svc> = svcs
        .iter()
        .filter(|s| {
            let n = image_name(&s.image);
            let known_image = svcs
                .iter()
                .any(|k| k.name != s.name && k.image == s.image && webapp_of(k).is_some());
            !driven.contains(&s.name)
                && s.port.is_some()
                && !INFRA.iter().any(|i| n.contains(i))
                && !known_image
        })
        .collect();
    let app = api_server(&candidates, &repo_names(top));
    // Milestone 432 (tentative number): a Strapi app's content types and uploads
    let strapi = app.and_then(|s| from_strapi(top).map(|x| (s, x)));
    if let Some((s, (found, _))) = &strapi {
        let port = s.port.unwrap_or(1337);
        for (lines, why) in found {
            let id = format!("r{res}");
            res += 1;
            body.push_str(&format!(
                "resource {id} http {}:{port}\n  service {}\n",
                host_of(s),
                s.name
            ));
            for l in lines {
                body.push_str(l);
                body.push('\n');
            }
            g.said.push(format!("{}: resource {id}, {why}", s.name));
        }
        ready.push((
            s.name.clone(),
            format!("hydo-drive ready http {}:{port} /_health", host_of(s)),
        ));
    }
    if let Some(s) = app.filter(|_| strapi.is_none()) {
        // (lines, why, whether a credential that the plan lacks or a guess may refuse it)
        let mut spec_of: Option<Value> = None;
        let hints = MainHints::of(top);
        let found = openapi_files(top).into_iter().find_map(|p| {
            let t = std::fs::read_to_string(&p).ok()?;
            // Milestone 479 (tentative number): a Swagger 2.0 description too (PhotoPrism's,
            // Gotify's), in OpenAPI 3's shape
            let spec = as_openapi3(hydo_compose::openapi::load_spec(&t).ok()?);
            let (l, w) = from_openapi_for(&spec, &hints)?;
            let secured = openapi_secured(&spec, &l);
            spec_of = Some(spec);
            Some((
                l,
                format!("{w}, {}", p.strip_prefix(top).unwrap_or(&p).display()),
                secured,
            ))
        });
        // Milestone 503 (tentative number): else the description in the code's comments
        let found = found.or_else(|| {
            let spec = jsdoc_spec(top)?;
            let (l, w) = from_openapi_for(&spec, &hints)?;
            let secured = openapi_secured(&spec, &l);
            spec_of = Some(spec);
            Some((
                l,
                format!("{w}, the @swagger comments of the code"),
                secured,
            ))
        });
        let mut writes = None;
        let found = found.or_else(|| {
            let w = crate::writescan::scan_writes(top);
            let f = from_routes(top, &w).map(|(l, why)| (l, why, true));
            writes = Some(w);
            f
        });
        // Milestone 551 (tentative number): else a write that the README or the docs show as a
        // curl command or an HTTP request (Dufs's `curl -T` upload with its `GET` download,
        // bug campaign X). Such a write needs no sign-in that the plan lacks unless the example
        // sends a header or a user that the guide names by a placeholder
        let found = found.or_else(|| {
            let mut names: Vec<String> = svcs.iter().map(|x| x.name.clone()).collect();
            names.extend(s.addr.clone());
            crate::docroutes::plan_of(top, s.port, &names)
        });
        // Milestone 445 (tentative number): an app with a documented default sign-in sends it
        // with every request (Grafana's admin:admin by basic authentication, campaign N), so
        // its writes need no sign-in that the plan lacks. Milestone 479 (tentative number): an
        // app whose administrator the Compose file names (PhotoPrism's `PHOTOPRISM_ADMIN_USER`
        // and `PHOTOPRISM_ADMIN_PASSWORD`) signs in as that user: through the description's
        // sign-in operation, else by basic authentication that the description declares; a
        // sign-in that only a guess gives (a route of the scan, or basic authentication that
        // nothing declares) leaves the write as uncertain as before
        // Milestone 552 (tentative number): the credentials and the kind of authentication that
        // the Compose environment sets come first (Dagu's `DAGU_AUTH_MODE=basic`, whose
        // description's sign-in route then answers that it is off)
        let found = match (found, default_signin(s), named_signin(s), env_auth(s)) {
            (Some((mut lines, why, secured)), None, _, Some(a)) => {
                let (line, how, sure) = env_auth_lines(&a, spec_of.as_ref());
                lines.insert(0, line);
                Some((lines, format!("{why}, signed in {how}"), secured && !sure))
            }
            (Some((mut lines, why, _)), Some(h), _, _) => {
                lines.insert(0, h);
                Some((
                    lines,
                    format!("{why}, with the image's documented default sign-in"),
                    false,
                ))
            }
            (Some((mut lines, why, secured)), None, Some((u, pw, names)), _) => {
                let (sign, how, sure) = signin_lines(spec_of.as_ref(), writes.as_ref(), &u, &pw);
                for (i, l) in sign.into_iter().enumerate() {
                    lines.insert(i, l);
                }
                Some((
                    lines,
                    format!(
                        "{why}, signed in as the user that the Compose file names ({names}) {how}"
                    ),
                    secured && !sure,
                ))
            }
            // Milestone 493 (tentative number): no account in the Compose file: the first user
            // that a setup or sign-up request makes, or the guide's default account
            (Some((mut lines, why, true)), None, None, _) => {
                let w = writes
                    .take()
                    .unwrap_or_else(|| crate::writescan::scan_writes(top));
                let found = match first_user_signin(top, spec_of.as_ref(), &w) {
                    Some((sign, how, sure)) => {
                        for (i, l) in sign.into_iter().enumerate() {
                            lines.insert(i, l);
                        }
                        Some((lines, format!("{why}, signed in as {how}"), !sure))
                    }
                    None => Some((lines, why, true)),
                };
                found
            }
            // Milestone 550 (tentative number): a write that the description refuses without a
            // sign-in, in a description without security (Shiori's), signs in as the first user
            // or the guide's default account when there is one, and stays as it was otherwise
            (Some((mut lines, why, false)), None, None, _)
                if spec_of
                    .as_ref()
                    .is_some_and(|sp| openapi_refuses_anonymous(sp, &lines)) =>
            {
                let w = writes
                    .take()
                    .unwrap_or_else(|| crate::writescan::scan_writes(top));
                match first_user_signin(top, spec_of.as_ref(), &w) {
                    Some((sign, how, sure)) => {
                        for (i, l) in sign.into_iter().enumerate() {
                            lines.insert(i, l);
                        }
                        Some((
                            lines,
                            format!("{why}, which the description refuses without a sign-in, signed in as {how}"),
                            !sure,
                        ))
                    }
                    None => Some((lines, why, false)),
                }
            }
            (f, _, _, _) => f,
        };
        // Milestone 550 (tentative number): an API key that the app reads from a file, which
        // the Compose file binds into this service (Etherpad's `APIKEY.txt`), goes with every
        // request in the header that the code takes it in
        let found = match found {
            Some((mut lines, why, unsure)) => {
                let k = keyf.get_or_insert_with(|| key_file(top)).clone();
                let base = k
                    .as_ref()
                    .and_then(|k| k.name.rsplit('/').next().map(str::to_string));
                let bound = base
                    .as_deref()
                    .and_then(|b| bound_text(manifest_text, &top.join("hydo"), &s.name, b));
                match (k, bound) {
                    (Some(k), Some(text)) if !text.trim().is_empty() => {
                        let key = text.trim().to_string();
                        let why = match &k.header {
                            Some(h) => {
                                // the key, not a guessed sign-in, in that header
                                let had = lines.len();
                                lines.retain(|l| {
                                    !l.to_ascii_lowercase()
                                        .starts_with(&format!("  header {}:", h.to_ascii_lowercase()))
                                });
                                let why = if lines.len() < had {
                                    format!("{why} (its header {h} gives way to the API key)")
                                } else {
                                    why
                                };
                                lines.insert(0, format!("  header {h}: {key}"));
                                format!(
                                    "{why}, with the API key that the Compose file binds at {} ({} reads it), in the header {h}",
                                    k.name, k.at
                                )
                            }
                            None => format!(
                                "{why}; the code reads an API key from {} ({}), which the Compose file binds, but the code does not say how a request sends it",
                                k.name, k.at
                            ),
                        };
                        key_said = true;
                        Some((lines, why, unsure))
                    }
                    _ => Some((lines, why, unsure)),
                }
            }
            None => None,
        };
        // Milestone 437 (tentative number): such a write, beside resources that hydo-drive or
        // hydo-sql write by their protocol, is a comment: its refusal at the trial write stopped
        // the run without faults of every other resource (Chatwoot's)
        let found = match found {
            Some((lines, why, true)) if res > 0 || sql => {
                let port = s.port.unwrap_or(80);
                body.push_str(&format!(
                    "# hydo onboard --auto: {why}; it may need a sign-in that the plan lacks, so it is left out\n# beside the resources above. Remove the `# ` of these lines to try it:\n# resource r{res} http {}:{port}\n#   service {}\n",
                    host_of(s),
                    s.name
                ));
                for l in &lines {
                    body.push_str(&format!("# {l}\n"));
                }
                g.said.push(format!(
                    "{}: no resource: {why} may need a sign-in that the plan lacks, and a refused trial write stops the run of every resource; it is a comment in hydo/workload/helper_drive.conf",
                    s.name
                ));
                None
            }
            Some((lines, why, _)) => Some((lines, why)),
            None => None,
        };
        if let Some((lines, why)) = found {
            let id = format!("r{res}");
            res += 1;
            let port = s.port.unwrap_or(80);
            body.push_str(&format!(
                "resource {id} http {}:{port}\n  service {}\n",
                host_of(s),
                s.name
            ));
            for l in lines {
                body.push_str(&l);
                body.push('\n');
            }
            ready.push((
                s.name.clone(),
                format!("hydo-drive ready http {}:{port}", host_of(s)),
            ));
            g.said.push(format!("{}: resource {id}, {why}", s.name));
        }
    }
    // Milestone 550 (tentative number): an API key file that no service binds: the app writes
    // a random key there at its first start, which the plan cannot know
    if let (Some(Some(k)), false) = (&keyf, key_said) {
        g.said.push(format!(
            "the code reads an API key from {} ({}) and writes a random one there when it is missing; bind a file with a test key at that path in the Compose file, and hydo onboard --auto sends it{}",
            k.name,
            k.at,
            k.header
                .as_ref()
                .map(|h| format!(" in the header {h}"))
                .unwrap_or_default()
        ));
    }
    for s in &svcs {
        if !g
            .said
            .iter()
            .any(|l| l.starts_with(&format!("{}:", s.name)))
        {
            g.said.push(if redis_with_password(s) {
                format!(
                    "{}: no resource: the store asks for a password (requirepass), which hydo-drive does not send; its readiness check is the import's",
                    s.name
                )
            } else {
                format!(
                    "{}: no resource (no known protocol, OpenAPI description or write route for it, and no curl command or HTTP request of a write in its README or docs)",
                    s.name
                )
            });
        }
    }
    if res == 0 && !sql {
        g.needs = Some(NEEDS_RESOURCE.to_string());
        let (host, port) = svcs
            .iter()
            .find(|s| s.port.is_some())
            .map(|s| (host_of(s), s.port.unwrap_or(80)))
            .unwrap_or(("127.0.0.1".into(), 80));
        body.push_str(&format!(
            "# No service got a resource. An example for an HTTP API, to edit and uncomment:\n\
             # resource r0 http {host}:{port}\n\
             #   write POST /items {{\"name\":\"{{v}}\"}}\n\
             #   sid json id\n\
             #   read /items/{{sid}}\n"
        ));
    }
    let settle = if async_http { 120 } else { 60 };
    plan.push_str(&format!("settle {settle}\n"));
    // Milestone 566 (tentative number): the retry tester, opt-in (`hydo onboard --auto
    // --retries`) until its epoch
    if retries_on() {
        let (b, said) = with_retries(&body, top);
        body = b;
        g.said.extend(said);
    }
    // Milestone 571 (tentative number): the consistency workload of the API, opt-in (`hydo
    // onboard --auto --consistency`)
    if consistency_on() {
        let (b, said) = with_consistency(&body, top);
        body = b;
        g.said.extend(said);
    }
    plan.push_str(&body);
    g.plan = plan;
    let drive = res > 0 || !sql;
    let ops = PlanOps::of(&g.plan);
    if !drive {
        g.manifest = rewrite(
            manifest_text,
            &ready,
            &together,
            settle,
            false,
            false,
            false,
        );
        add_promises(&mut g, manifest_text, top);
        return Ok(g);
    }
    g.files.extend(drive_files(&ops, replicas_at_all));
    g.files.extend(api_files(&g.plan));
    if !ops.documented.is_empty() {
        g.files.push((
            "known-findings.yaml".into(),
            known_findings(&ops.documented),
        ));
    }
    g.manifest = rewrite(
        manifest_text,
        &ready,
        &together,
        settle,
        true,
        !ops.documented.is_empty(),
        ops.keeps,
    );
    if ops.retries {
        g.manifest = with_effects_claim(&g.manifest);
    }
    g.manifest = with_api_checks(&g.manifest, &api_resources(&g.plan));
    for s in &svcs {
        let is_mastodon = webapp_of(s).is_some_and(|w| w.3.starts_with("Mastodon"));
        if let (true, Some(a)) = (is_mastodon, &s.addr) {
            if let Some(m) = mastodon_host(&g.manifest, &s.name, a) {
                g.manifest = m;
                g.said.push(format!(
                    "{}: ALTERNATE_DOMAINS gets its address {a}, which hydo-drive names in its Host header",
                    s.name
                ));
            }
        }
    }
    for s in &svcs {
        let is_rocketchat = webapp_of(s).is_some_and(|w| w.3.starts_with("Rocket.Chat"));
        if !is_rocketchat {
            continue;
        }
        match add_env(
            &g.manifest,
            &s.name,
            ROCKETCHAT_ENV,
            "hydo onboard --auto: hydo-drive signs in as this admin and writes through the REST API",
        ) {
            Some((m, added)) => {
                g.manifest = m;
                if !added.is_empty() {
                    g.said.push(format!(
                        "{}: its environment gets {} for hydo-drive's sign-in and writes",
                        s.name,
                        added.join(", ")
                    ));
                }
            }
            None => g.said.push(format!(
                "{}: no env: block to add what hydo-drive needs: {}",
                s.name,
                ROCKETCHAT_ENV
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }
    // Milestone 445 (tentative number): what Listmonk's sign-in and ntfy's request limit need in
    // the service's environment
    for s in &svcs {
        let Some(why) = webapp_of(s).map(|w| w.3) else {
            continue;
        };
        let (pairs, what): (&[(&str, &str)], &str) = if why.starts_with("Listmonk") {
            (
                LISTMONK_ENV,
                "hydo onboard --auto: Listmonk creates this administrator at its first start, and hydo-drive signs in as it",
            )
        } else if why.starts_with("ntfy") {
            (
                NTFY_ENV,
                "hydo onboard --auto: hydo-drive's commands are one visitor, which ntfy limits to 60 requests at once",
            )
        } else {
            continue;
        };
        match add_env(&g.manifest, &s.name, pairs, what) {
            Some((m, added)) => {
                g.manifest = m;
                if !added.is_empty() {
                    g.said.push(format!(
                        "{}: its environment gets {} for hydo-drive",
                        s.name,
                        added.join(", ")
                    ));
                }
            }
            None => g.said.push(format!(
                "{}: no env: block to add what hydo-drive needs: {}",
                s.name,
                pairs
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }
    if let Some((s, _)) = &strapi {
        match uploads_volume(&g.manifest, &s.name) {
            Some(m) => {
                g.manifest = m;
                g.said.push(format!(
                    "{}: its uploads folder is a volume on the data disk (vol/{}-uploads), not a copy in the read-only root",
                    s.name, s.name
                ));
            }
            None => g.said.push(format!(
                "{}: no bind mount of public/uploads to make a volume: the uploads need a writable folder there",
                s.name
            )),
        }
    }
    add_promises(&mut g, manifest_text, top);
    Ok(g)
}

/// Milestone 560 (tentative number): promise mining. The promises that the repository's schema
/// and code declare become `hydo/promises.yaml` and, for confidence medium and high, checks of
/// `hydo/checks/` (docs/design/promise-mining.md).
fn add_promises(g: &mut Generated, manifest_text: &str, top: &Path) {
    let (files, said) = crate::promises::for_auto(top, manifest_text, &g.files);
    for (p, t, _) in files {
        if !g.files.iter().any(|(q, _)| *q == p) {
            g.files.push((p, t));
        }
    }
    if let Some(l) = said {
        g.said.push(l);
    }
}

/// What the plan's lines of Milestone 429 ask of the commands and the manifest.
#[derive(Debug, Default)]
pub struct PlanOps {
    pub list: bool,
    pub patch: bool,
    /// The plan keeps names from `init` (`keep`, or an `aggregate`'s value), which the run's
    /// records must carry (`test.first_records`).
    pub keeps: bool,
    /// The longest `ends` of a `job` (300 s without one).
    pub job_ends: Option<u64>,
    /// The resources with a `documented` line, with its reason.
    pub documented: Vec<(String, String)>,
    /// Milestone 566 (tentative number): a resource has a `retry` line, so the read-back counts
    /// each item's effects and the check claims `effects: at-most-one`.
    pub retries: bool,
}

impl PlanOps {
    pub fn of(plan: &str) -> PlanOps {
        let mut o = PlanOps::default();
        let mut rid = String::new();
        for l in plan.lines() {
            if let Some(r) = l.strip_prefix("resource ") {
                rid = r.split_whitespace().next().unwrap_or("").to_string();
                continue;
            }
            let t = l.trim_start();
            let (k, rest) = t.split_once(' ').unwrap_or((t, ""));
            match k {
                "list" => o.list = true,
                "patch" => o.patch = true,
                "keep" | "aggregate" => o.keeps = true,
                "job" => o.job_ends = Some(o.job_ends.unwrap_or(0).max(300)),
                "ends" => {
                    if let Ok(n) = rest.trim().parse::<u64>() {
                        o.job_ends = Some(n);
                    }
                }
                "documented" => o.documented.push((
                    rid.clone(),
                    rest.split_once(' ').map(|x| x.1).unwrap_or("").to_string(),
                )),
                "retry" => o.retries = true,
                _ => {}
            }
        }
        o
    }
}

/// The finding key of a resource's documented loss: hydo-drive's assertion
/// `drive.<id>.documented_loss` (hydo-drive's src/ops.rs), as the explorer keys a run whose only
/// failure is that assertion (its verdict `VIOLATION assertion <id>`; numbers become `#`, so
/// every resource's documented loss has one key).
pub fn documented_key(rid: &str) -> String {
    let f = hydo_results::Finding {
        kind: hydo_results::kind::ASSERTION.into(),
        status: hydo_results::status::VIOLATION.into(),
        ..Default::default()
    };
    hydo_explore::findkey::of_verdict(
        &format!("VIOLATION assertion drive.{rid}.documented_loss"),
        &[f],
    )
    .map(|x| x.2)
    .unwrap_or_default()
}

/// `hydo/known-findings.yaml` with the plan's documented losses (Milestone 429): `hydo onboard
/// --auto` passes it to its exploration (`--known-findings`), so such a loss is reported as
/// known, by the system's settings, and neither re-run nor shrunk.
pub fn known_findings(documented: &[(String, String)]) -> String {
    let mut o = String::from(
        "# The findings that this project accepts (hydo ci accept; docs/design/ci.md). `hydo onboard --auto`\n\
         # wrote the losses that the systems document for their settings (hydo-drive's `documented`\n\
         # lines): an exploration with --known-findings reports them as known, not as failures.\n\
         format: 1\naccepted:\n",
    );
    // one entry per key, with the reasons of every resource that has it
    let mut by: Vec<(String, String, Vec<String>)> = Vec::new();
    for (rid, why) in documented {
        let k = documented_key(rid);
        let line = format!("{rid}: {why}");
        match by.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.2.push(line),
            None => by.push((k, rid.clone(), vec![line])),
        }
    }
    for (k, rid, why) in by {
        o.push_str(&format!(
            "  - key: {k}\n    title: \"VIOLATION assertion drive.{rid}.documented_loss\"\n    reason: \"{}\"\n",
            why.join("; ").replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    o
}

/// Milestone 545 (tentative number): the line that the invariant `services_answer` prints for
/// a service that does not answer on its port, before the service's name.
pub const SILENT_PORT: &str = "hydo onboard --auto: no answer on its port: ";

/// Milestone 540 (tentative number), Milestone 545 (tentative number): the invariant
/// `services_answer` of a folder that `--auto` writes, as the text of `invariants:` (empty when
/// no service has an address and a port): each service with a port answers on it within 180 s
/// after the faults end, and a service that does not is named with its port. A readiness probe
/// of a service may ask another thing than its port (Hi Events's `php-fpm-healthcheck`, while
/// its web server never started), and a plan without a resource on that service never asks
/// the port: before, such a run without faults passed.
pub fn services_answer(manifest: &str, why: &str) -> String {
    let probes: Vec<String> = services(manifest)
        .unwrap_or_default()
        .iter()
        .filter(|s| !s.job)
        .filter_map(|s| {
            let (a, p) = (s.addr.as_ref()?, s.port?);
            Some(format!(
                "/bin/busybox nc -z -w 2 {a} {p} || {{ echo '{SILENT_PORT}{} {p} ({a}:{p})'; f=1; }}",
                s.name
            ))
        })
        .collect();
    if probes.is_empty() {
        return String::new();
    }
    format!(
        "invariants:   # hydo onboard --auto: {why}\n  - id: services_answer\n    msg: every service with a port answers on it after the faults end\n    type: eventually\n    cmd: \"f=0; {}; exit $f\"\n    after: heal\n    within: 180\n",
        probes.join("; ")
    )
}

/// Milestone 545 (tentative number): the services and ports that the invariant
/// `services_answer` found silent in a run's verdict or logs, as `<service> <port>
/// (<addr>:<port>)`.
pub fn silent_ports(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, _) in text.match_indices(SILENT_PORT) {
        // the command's own text (a log that shows the invariant) is no output of it
        if text[..i].ends_with("echo '") {
            continue;
        }
        let rest = &text[i + SILENT_PORT.len()..];
        let Some(end) = rest.find(')') else { continue };
        let one = rest[..=end].to_string();
        if !out.contains(&one) {
            out.push(one);
        }
    }
    out
}

/// The import's manifest with the TODO placeholders replaced.
pub fn rewrite(
    text: &str,
    ready: &[(String, String)],
    together: &[String],
    settle: u64,
    drive: bool,
    faults_file: bool,
    first_records: bool,
) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut top = String::new();
    let mut svc = String::new();
    let mut skip_indent: Option<usize> = None;
    let has = |k: &str| text.lines().any(|l| l.starts_with(&format!("{k}:")));
    let lines: Vec<&str> = text.lines().collect();
    // a service's `# ready: TODO` comment comes before its `- name:` line
    let next_name = |from: usize| -> String {
        lines[from..]
            .iter()
            .find_map(|l| l.trim_start().strip_prefix("- name: "))
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .to_string()
    };
    let mut todo_block = false;
    out.push("# `hydo onboard --auto` replaced the import's placeholders with the workload and the checks of".into());
    out.push("# hydo's ready-made client hydo-drive (hydo/workload/helper_drive.conf; MANIFEST.md, \"A client".into());
    out.push("# without code\").".into());
    // Milestone 523 (tentative number): the import's steps for a person (the placeholders, the
    // TODO invariant to delete) are done; a header that still named them misled three of the
    // sessions of Milestone 509
    let head_end = lines
        .iter()
        .position(|l| !l.starts_with('#'))
        .unwrap_or(lines.len());
    let mut import_steps = false;
    for (i, l) in lines.iter().enumerate() {
        let l = *l;
        if i < head_end {
            if l.starts_with("# A STARTING POINT") {
                import_steps = true;
            }
            if import_steps {
                if l.starts_with("# 3. hydo build") {
                    import_steps = false;
                }
                continue;
            }
        }
        let ind = l.len() - l.trim_start().len();
        if ind == 0 && l.starts_with("# TODO(") {
            todo_block = true;
            continue;
        }
        if todo_block && ind == 0 && l.starts_with('#') {
            continue;
        }
        todo_block = false;
        if l.trim_start().starts_with("# ready: TODO")
            && ready.iter().any(|(n, _)| *n == next_name(i))
        {
            continue;
        }
        if let Some(si) = skip_indent {
            if l.trim().is_empty() || ind > si {
                continue;
            }
            skip_indent = None;
        }
        if ind == 0 && !l.trim().is_empty() && !l.starts_with('#') {
            top = l.split(':').next().unwrap_or("").to_string();
            if top == "invariants" {
                skip_indent = Some(0);
                continue;
            }
        }
        let t = l.trim_start();
        if top == "description" && ind == 0 && l.contains("TODO") {
            // Milestone 523 (tentative number): a plan without a resource drives no API, and the
            // description says so instead of naming hydo-drive's writes (Unleash's SQL-only plan)
            let what = if drive { DESC_DRIVE } else { DESC_SQL };
            out.push(l.replace("TODO: what is tested", what));
            continue;
        }
        if l.starts_with("guest:")
            && (!text.contains("clock_after_cut") || (faults_file && !text.contains("faults_file")))
        {
            out.push(l.to_string());
            if !text.contains("clock_after_cut") {
                out.push(
                    "  clock_after_cut: 60   # a real machine's clock runs on across a power cut"
                        .into(),
                );
            }
            if faults_file && !text.contains("faults_file") {
                out.push("  faults_file: true     # hydo-drive tells a documented loss by the run's faults ($HYDO_FAULTS)".into());
            }
            continue;
        }
        if top == "services" {
            if let Some(n) = t.strip_prefix("- name: ") {
                svc = n.trim().trim_matches('"').to_string();
            }
            if t.starts_with("ready: ") {
                if let Some((_, r)) = ready.iter().find(|(n, _)| *n == svc) {
                    let pad = " ".repeat(ind);
                    if !(t == "ready: \"true\"" || t.starts_with("ready: \"true\"")) {
                        // the Compose healthcheck may need a tool that the image lacks
                        out.push(format!(
                            "{pad}# the import's check: {}",
                            t.trim_start_matches("ready: ")
                        ));
                    }
                    out.push(format!(
                        "{pad}ready: \"{r}\"   # hydo-drive's probe of its protocol"
                    ));
                    if !text.contains("ready_timeout:") {
                        out.push(format!("{pad}ready_timeout: 120"));
                    }
                    // the service's own lines: from its `- name:` to the next one or the
                    // next top-level key
                    let from = lines[..i]
                        .iter()
                        .rposition(|x| x.trim_start().starts_with("- name: "))
                        .unwrap_or(i);
                    let to = lines[i + 1..]
                        .iter()
                        .position(|x| {
                            x.trim_start().starts_with("- name: ")
                                || (!x.is_empty() && !x.starts_with(' ') && !x.starts_with('#'))
                        })
                        .map_or(lines.len(), |k| i + 1 + k);
                    let has_start_after = lines[from..to]
                        .iter()
                        .any(|x| x.trim_start().starts_with("start_after:"));
                    if together.contains(&svc) && !has_start_after {
                        out.push(format!(
                            "{pad}start_after: started   # the controllers form their quorum together: no wait for the readiness of the one before"
                        ));
                    }
                    continue;
                }
            }
        }
        if top == "workload" && ind == 2 && t.starts_with("run:") {
            skip_indent = Some(2);
            continue;
        }
        out.push(l.to_string());
    }
    let mut s = out.join("\n");
    s.push('\n');
    if faults_file && !has("guest") {
        s.push_str("guest:\n  faults_file: true     # hydo-drive tells a documented loss by the run's faults ($HYDO_FAULTS)\n");
    }
    if !has("test") {
        s.push_str(&format!(
            "test:   # the commands of workload/ (hydo-drive, hydo-sql): two writers a round\n  parallel: 2\n  per_round: 2\n  round_ms: 300\n  command_timeout: {}\n",
            settle + 60
        ));
        // Milestone 429: the names that `hydo-drive init` keeps (a channel's id, an aggregate's
        // value) are lines of $HYDO_OUTCOMES; without this the run's file starts empty, and a
        // recovery boot after a power cut had none of them
        if first_records {
            s.push_str("  first_records: true   # hydo-drive init's kept names ($HYDO_OUTCOMES) stay for the run and its recovery boot\n");
        }
    }
    if !has("errors") {
        s.push_str("errors: true   # the services' ERROR lines and panics become findings (hydo/known-errors.yaml)\n");
    }
    if !has("checks") && drive {
        s.push_str("checks:\n");
        s.push_str(DRIVE_CHECK_ITEM);
    }
    // Milestone 545 (tentative number): every service with a port answers on it, also where
    // the plan and the readiness probes never ask that port (the import's own invariants are
    // placeholders, left out above)
    s.push_str(&services_answer(
        &s,
        "each service with a port answers on it",
    ));
    s
}

/// The commands and checks that drive a plan whose operations are `ops` (`replicas`: a resource
/// has a `replica` line): `hydo-drive init`, its writes, and the checks of what it wrote.
fn drive_files(ops: &PlanOps, replicas: bool) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    files.push((
        "workload/first_drive_init".into(),
        "#!/bin/sh\n# hydo: timeout=150\n# The plan's setup, then one trial write and read per resource: a plan that the system\n# refuses stops the run here with one line that names the line to fix.\nexec hydo-drive init --wait 120\n".into(),
    ));
    files.push((
        "workload/parallel_driver_drive_write".into(),
        "#!/bin/sh\n# hydo: timeout=30\n# One write of a new item, recorded in the messages history drive (hydo-drive).\nexec hydo-drive write\n".into(),
    ));
    // Milestone 427: within 180 s, because a web app such as Directus needs about 60 s after a
    // power cut's restart before it signs in again, and its readiness may take 120 s
    files.push((
        "checks/eventually_drive_serves".into(),
        "#!/bin/sh\n# hydo: within=180 after=heal poll=2\n# hydo-msg: every resource takes a write and shows it after the faults end\nexec hydo-drive serves\n".into(),
    ));
    // Milestone 429: the operations of the plan's new lines
    if ops.list {
        files.push((
            "workload/parallel_driver_drive_list".into(),
            "#!/bin/sh\n# hydo: timeout=30\n# One read of a collection's list, as a client makes it (hydo-drive); the read-back judges\n# the lists at the end.\nexec hydo-drive list\n".into(),
        ));
    }
    if ops.patch {
        files.push((
            "workload/parallel_driver_drive_patch".into(),
            "#!/bin/sh\n# hydo: timeout=30\n# One partial update of the plan's `patch` line while other commands write (hydo-drive).\nexec hydo-drive patch\n".into(),
        ));
    }
    if let Some(ends) = ops.job_ends {
        files.push((
            "workload/parallel_driver_drive_job".into(),
            "#!/bin/sh\n# hydo: timeout=30\n# One job that the API acknowledges before it is done (hydo-drive).\nexec hydo-drive job\n".into(),
        ));
        files.push((
            "checks/eventually_drive_jobs".into(),
            format!("#!/bin/sh\n# hydo: within={ends} after=heal poll=5\n# hydo-msg: every job that the system acknowledged ends (in a state of the plan's `done` line) after the faults end\nexec hydo-drive jobs\n"),
        ));
    }
    if replicas {
        files.push((
            "checks/eventually_drive_replicas".into(),
            "#!/bin/sh\n# hydo: within=60 after=heal poll=2\n# hydo-msg: every replica holds what its primary holds after the faults end\nexec hydo-drive replicas\n".into(),
        ));
    }
    files
}

/// Milestone 566 (tentative number): the claim that each request id has at most one effect,
/// which the read-back's counts (`f=<count>`) of a plan with `retry` lines judge.
const EFFECTS_CLAIM: &str = "      effects: at-most-one         # a retry with the same key makes no second effect (hydo-drive counts each item's effects)\n";

/// The messages check over what hydo-drive wrote, as an item of `checks:`; with the claim
/// `effects: at-most-one` when the plan retries (Milestone 566, tentative number).
pub fn drive_check_item(retries: bool) -> String {
    if retries {
        format!("{DRIVE_CHECK_ITEM}{EFFECTS_CLAIM}")
    } else {
        DRIVE_CHECK_ITEM.to_string()
    }
}

/// A manifest whose drive check gets the claim `effects: at-most-one` (Milestone 566,
/// tentative number); one that has it, or has no drive check, stays as it is.
pub fn with_effects_claim(manifest: &str) -> String {
    if manifest.contains("effects: at-most-one") || !manifest.contains(DRIVE_CHECK_ITEM) {
        return manifest.to_string();
    }
    manifest.replacen(DRIVE_CHECK_ITEM, &drive_check_item(true), 1)
}

/// Milestone 566 (tentative number): whether `hydo onboard --auto` writes the retry tester's
/// lines: from the epoch that makes it the default
/// ([`hydo_image::EpochDefaults::drive_retries`]), and before it with `hydo onboard --auto
/// --retries`, which sets this.
pub static RETRIES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn retries_on() -> bool {
    RETRIES.load(std::sync::atomic::Ordering::Relaxed)
        || hydo_image::defaults(hydo_image::EPOCH, "x86_64").drive_retries
}

/// The fields of a write's body that carry a client's key of the request when the plan puts the
/// item's id there (`"eventId":"{id}"`): an event id, an idempotency key, an external reference,
/// or the record's own id that the client chooses.
const KEY_FIELDS: &[&str] = &[
    "id",
    "uid",
    "uuid",
    "eventid",
    "event_id",
    "idempotencykey",
    "idempotency_key",
    "externalid",
    "external_id",
    "transactionid",
    "transaction_id",
    "reference",
    "requestid",
    "request_id",
    "dedupid",
    "dedup_id",
    "deduplicationid",
    "deduplication_id",
];

/// The body field of a write line that carries the item's id as the request's key, if any.
pub fn body_key(write: &str) -> Option<String> {
    let re = regex::Regex::new(r#""([A-Za-z_]+)"\s*:\s*"\{id\}""#).ok()?;
    let found = re
        .captures_iter(write)
        .map(|c| c[1].to_string())
        .find(|f| KEY_FIELDS.contains(&f.to_ascii_lowercase().as_str()));
    found
}

/// The idempotency header that the app's API reads: in its OpenAPI description (a header
/// parameter), else in its code (a string `Idempotency-Key`, `X-Idempotency-Key`, or Django's
/// `HTTP_X_IDEMPOTENCY_KEY`). The spelling that occurs most often, the first on a tie.
pub fn idempotency_header(top: &Path) -> Option<String> {
    let lit =
        regex::Regex::new(r#"["'`]((?i:(?:x-)?idempotency-key)|HTTP_(?:X_)?IDEMPOTENCY_KEY)["'`]"#)
            .ok()?;
    let mut seen: Vec<(String, usize)> = Vec::new();
    let mut note = |h: String| match seen.iter_mut().find(|x| x.0.eq_ignore_ascii_case(&h)) {
        Some(x) => x.1 += 1,
        None => seen.push((h, 1)),
    };
    let header_of = |w: &str| -> String {
        match w.strip_prefix("HTTP_") {
            // Django's request.META name of the header
            Some(m) => m
                .split('_')
                .map(|p| {
                    let p = p.to_ascii_lowercase();
                    let mut c = p.chars();
                    c.next()
                        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join("-"),
            None => w.to_string(),
        }
    };
    for f in openapi_files(top) {
        if let Ok(t) = std::fs::read_to_string(&f) {
            for c in lit.captures_iter(&t) {
                note(header_of(&c[1]));
            }
        }
    }
    each_source(top, 20_000, &mut |_, t| {
        for c in lit.captures_iter(t) {
            note(header_of(&c[1]));
        }
    });
    let best = seen.iter().map(|x| x.1).max()?;
    seen.into_iter().find(|x| x.1 == best).map(|x| x.0)
}

/// The window of the retries that `--auto` writes, in seconds, and how often an acknowledged
/// write is sent once more (every 4th).
pub const RETRY_LINE: &str = "  retry 60 4";

/// Milestone 566 (tentative number): the plan's resources with the retry tester's lines. An HTTP
/// resource whose write creates (`POST`) and carries a key gets them: the app's idempotency
/// header (each write sends its item's id there), else a field of the body that holds the item's
/// id (`"eventId":"{id}"`). A write without a key gets none, because a client that sends it again
/// makes a second record by design. Returns the plan's resource lines and one line per resource
/// for the report.
pub fn with_retries(body: &str, top: &Path) -> (String, Vec<String>) {
    let mut header: Option<Option<String>> = None;
    let mut out: Vec<String> = Vec::new();
    let mut said = Vec::new();
    // the lines of one resource, written when the next starts
    let mut block: Vec<String> = Vec::new();
    let mut flush = |block: &mut Vec<String>, out: &mut Vec<String>, said: &mut Vec<String>| {
        let Some(head) = block.first().cloned() else {
            return;
        };
        let rid = head.split_whitespace().nth(1).unwrap_or("").to_string();
        let write = block
            .iter()
            .find(|l| l.trim_start().starts_with("write "))
            .cloned();
        let http = head.split_whitespace().nth(2) == Some("http");
        let has_retry = block.iter().any(|l| l.trim_start().starts_with("retry "));
        if let (true, false, Some(w)) = (http, has_retry, write) {
            let posts = w.trim_start().starts_with("write POST ");
            let key = if posts {
                match header
                    .get_or_insert_with(|| idempotency_header(top))
                    .clone()
                {
                    Some(h) => Some((
                        format!("  idempotency header {h}"),
                        format!("the header {h}, which the app reads"),
                    )),
                    None => body_key(&w).map(|f| {
                        (
                            String::new(),
                            format!("the field {f} of the write's body, which holds the item's id"),
                        )
                    }),
                }
            } else {
                None
            };
            match key {
                Some((line, why)) => {
                    block.push("  # hydo onboard --auto: the retry tester (docs/design/retry-tester.md): after the faults the".into());
                    block.push("  # read-back sends each write without a clear answer again with the same key and body".into());
                    if !line.is_empty() {
                        block.push(line);
                    }
                    block.push(RETRY_LINE.into());
                    // a unique id in the body: a second create of it conflicts, and HTTP's answer
                    // for that is 409 (Svix's eventId), which says the effect is there already
                    let dup = body_key(&w);
                    if let Some(f) = &dup {
                        block.push(format!("  dup 409                         # a second create of the same {f} answers 409"));
                    }
                    said.push(format!(
                        "{rid}: retried with the same key after the faults (the key: {why}{})",
                        dup.map(|f| format!("; a 409 to a retry says that the {f} exists"))
                            .unwrap_or_default()
                    ));
                }
                None if posts => said.push(format!(
                    "{rid}: not retried: its write carries no key (no idempotency header in the code or the API description, and no key field such as eventId with the item's id in its body), so a retry would make a second record by design"
                )),
                None => {}
            }
        }
        out.append(block);
    };
    for l in body.lines() {
        if l.starts_with("resource ") || (!l.starts_with(' ') && !block.is_empty()) {
            flush(&mut block, &mut out, &mut said);
        }
        if l.starts_with("resource ") || !block.is_empty() {
            block.push(l.to_string());
        } else {
            out.push(l.to_string());
        }
    }
    flush(&mut block, &mut out, &mut said);
    let mut t = out.join("\n");
    if body.ends_with('\n') {
        t.push('\n');
    }
    (t, said)
}

/// The messages check over what hydo-drive wrote, as an item of `checks:`.
const DRIVE_CHECK_ITEM: &str = "  - id: writes\n    type: messages\n    history: drive                 # hydo-drive records every write here\n    msg: every write that the system acknowledged is still there\n    final: hydo-drive readback     # the read-back of every acknowledged write\n    claims:\n      acked_outcome:\n        effect: recorded\n";

/// Milestone 571 (tentative number): whether `hydo onboard --auto` writes the consistency
/// workload of the API: with `hydo onboard --auto --consistency`, which sets this. It adds
/// requests to every run, so no epoch makes it the default yet (docs/design/api-consistency.md).
pub static CONSISTENCY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn consistency_on() -> bool {
    CONSISTENCY.load(std::sync::atomic::Ordering::Relaxed)
}

/// The HTTP resources of a plan with an `update` or a `delete` line: the ones that `hydo-drive
/// api` drives.
pub fn api_resources(plan: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur: Option<String> = None;
    for l in plan.lines() {
        if let Some(rest) = l.strip_prefix("resource ") {
            let f: Vec<&str> = rest.split_whitespace().collect();
            cur = (f.get(1) == Some(&"http")).then(|| f[0].to_string());
            continue;
        }
        let t = l.trim_start();
        if (t.starts_with("update ") || t.starts_with("delete ")) && l.starts_with(' ') {
            if let Some(r) = &cur {
                if !out.contains(r) {
                    out.push(r.clone());
                }
            }
        }
    }
    out
}

/// The workload command of each resource that `hydo-drive api` drives.
pub fn api_files(plan: &str) -> Vec<(String, String)> {
    api_resources(plan)
        .into_iter()
        .map(|r| {
            (
                format!("workload/parallel_driver_api_{r}"),
                format!("#!/bin/sh\n# hydo: timeout=120\n# One session of concurrent clients that create, update, read, list and delete objects of\n# resource {r}, recorded in the history api.{r} (hydo-drive api; the check api.{r}).\nexec hydo-drive api --resource {r}\n"),
            )
        })
        .collect()
}

/// The `api-consistency` check of a resource, as an item of `checks:`.
pub fn api_check_item(rid: &str) -> String {
    format!("  - id: api.{rid}\n    type: api-consistency\n    history: api.{rid}               # hydo-drive api records every request here\n    msg: the API of resource {rid}\n    final: hydo-drive api-final --resource {rid}   # every object and the list again after the faults heal\n")
}

/// A manifest with the `api-consistency` check of each resource after its drive check; one that
/// has them, or has no drive check, stays as it is.
pub fn with_api_checks(manifest: &str, rids: &[String]) -> String {
    let add: String = rids
        .iter()
        .filter(|r| !manifest.contains(&format!("history: api.{r} ")))
        .map(|r| api_check_item(r))
        .collect();
    if add.is_empty() {
        return manifest.to_string();
    }
    let Some(k) = manifest.find(DRIVE_CHECK_ITEM) else {
        return manifest.to_string();
    };
    // after the drive check's own lines (its claims may have grown, Milestone 566)
    let mut end = k + DRIVE_CHECK_ITEM.len();
    for l in manifest[end..].split_inclusive('\n') {
        if l.starts_with("      ") {
            end += l.len();
        } else {
            break;
        }
    }
    format!("{}{add}{}", &manifest[..end], &manifest[end..])
}

/// The field of a JSON write body that holds the item's value (`"title":"{v}"`), at its top.
pub fn value_field(write: &str) -> Option<String> {
    let body = write.splitn(4, ' ').nth(3)?;
    let re = regex::Regex::new(r#"^\s*\{.*?"([A-Za-z_][A-Za-z0-9_]*)"\s*:\s*"\{v\}""#).ok()?;
    let c = re.captures(body)?;
    // only a field of the top object: no `{` between the start and the field
    let head = &body[..c.get(1)?.start()];
    (head.matches('{').count() == 1).then(|| c[1].to_string())
}

/// What an API offers for one item path (`/notes/{x}`): an update (method), a delete, and
/// whether its updates take `If-Match` (a header parameter, or a `412` answer).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ItemOps {
    pub update: Option<String>,
    pub delete: bool,
    pub if_match: bool,
}

/// The update and the delete of an item path in an OpenAPI description.
pub fn openapi_item_ops(spec: &Value, item: &str) -> ItemOps {
    let mut o = ItemOps::default();
    let Some(paths) = spec.get("paths").and_then(Value::as_object) else {
        return o;
    };
    let base = spec_base(spec);
    let want = path_shape(item);
    for (p, ops) in paths {
        if path_shape(&format!("{base}{p}")) != want && path_shape(p) != want {
            continue;
        }
        for m in ["put", "patch"] {
            if let (None, Some(op)) = (&o.update, ops.get(m)) {
                o.update = Some(m.to_ascii_uppercase());
                let params = op
                    .get("parameters")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let named = params.iter().any(|x| {
                    let x = resolve(spec, x);
                    x.get("in").and_then(Value::as_str) == Some("header")
                        && x.get("name")
                            .and_then(Value::as_str)
                            .is_some_and(|n| n.eq_ignore_ascii_case("if-match"))
                });
                let precond = op
                    .get("responses")
                    .and_then(Value::as_object)
                    .is_some_and(|r| r.contains_key("412"));
                o.if_match = named || precond;
            }
        }
        if ops.get("delete").is_some() {
            o.delete = true;
        }
    }
    o
}

/// The update and the delete of an item path among the write routes that the scan found.
pub fn route_item_ops(routes: &[crate::writescan::Route], item: &str) -> ItemOps {
    let want = path_shape(item);
    let mut o = ItemOps::default();
    for r in routes {
        if path_shape(&r.path) != want {
            continue;
        }
        match r.method.as_str() {
            "PUT" | "PATCH" if o.update.is_none() => o.update = Some(r.method.clone()),
            "DELETE" => o.delete = true,
            _ => {}
        }
    }
    o
}

/// Milestone 571 (tentative number): the plan's HTTP resources with the consistency workload's
/// lines. A resource whose write creates (`POST` or `PUT`) and whose read takes the item's id
/// gets the update and the delete of that item path, from the OpenAPI description, else from the
/// write routes of the code: `update <METHOD> <read path> <the write's body>`, `delete DELETE
/// <read path>`, the body's field that holds `{v}`, and `version header ETag` when the update
/// takes `If-Match`. Returns the plan's resource lines and one line per resource for the report.
pub fn with_consistency(body: &str, top: &Path) -> (String, Vec<String>) {
    let specs: Vec<Value> = openapi_files(top)
        .into_iter()
        .filter_map(|p| {
            let t = std::fs::read_to_string(&p).ok()?;
            Some(as_openapi3(hydo_compose::openapi::load_spec(&t).ok()?))
        })
        .collect();
    let mut routes: Option<Vec<crate::writescan::Route>> = None;
    let mut out = String::new();
    let mut said = Vec::new();
    let mut block: Vec<String> = Vec::new();
    let mut flush = |block: &mut Vec<String>, out: &mut String, said: &mut Vec<String>| {
        if block.is_empty() {
            return;
        }
        let head = block[0].clone();
        let f: Vec<&str> = head.split_whitespace().collect();
        let line = |k: &str| {
            block
                .iter()
                .find(|l| l.trim_start().starts_with(&format!("{k} ")))
                .cloned()
        };
        let has = |k: &str| line(k).is_some();
        let (write, read) = (line("write"), line("read"));
        let item = read.as_ref().and_then(|r| {
            let p = r.trim_start().strip_prefix("read ")?.trim();
            (p.starts_with('/') && (p.contains("{sid}") || p.contains("{id}")) && !p.contains(' '))
                .then(|| p.to_string())
        });
        if f.get(2) == Some(&"http") && !has("update") && !has("delete") {
            if let (Some(w), Some(item)) = (&write, &item) {
                let ops = specs
                    .iter()
                    .map(|s| openapi_item_ops(s, item))
                    .find(|o| o.update.is_some() || o.delete)
                    .unwrap_or_else(|| {
                        let rs =
                            routes.get_or_insert_with(|| crate::writescan::scan_writes(top).routes);
                        route_item_ops(rs, item)
                    });
                let rid = f.get(1).copied().unwrap_or("r0");
                let wbody = w
                    .trim_start()
                    .splitn(4, ' ')
                    .nth(3)
                    .unwrap_or("")
                    .to_string();
                let mut add = Vec::new();
                if let Some(m) = &ops.update {
                    if wbody.contains("{v}") && !wbody.starts_with("multipart ") {
                        add.push(format!("  update {m} {item} {wbody}"));
                    }
                }
                if ops.delete {
                    add.push(format!("  delete DELETE {item}"));
                }
                if !add.is_empty() {
                    if let Some(fd) = value_field(w.trim_start()) {
                        add.push(format!("  field {fd}"));
                    }
                    if ops.if_match && add.iter().any(|l| l.starts_with("  update ")) {
                        add.push("  version header ETag".into());
                    }
                    said.push(format!(
                        "{rid}: the consistency workload (hydo-drive api): {}",
                        add.iter().map(|l| l.trim()).collect::<Vec<_>>().join("; ")
                    ));
                    block.extend(add);
                } else {
                    said.push(format!(
                        "{rid}: no consistency workload: the API shows no update or delete of {item}"
                    ));
                }
            }
        }
        for l in block.drain(..) {
            out.push_str(&l);
            out.push('\n');
        }
    };
    for l in body.lines() {
        if l.starts_with("resource ") {
            flush(&mut block, &mut out, &mut said);
            block.push(l.to_string());
        } else if !block.is_empty() && (l.starts_with(' ') || l.starts_with('\t')) {
            block.push(l.to_string());
        } else {
            flush(&mut block, &mut out, &mut said);
            out.push_str(l);
            out.push('\n');
        }
    }
    flush(&mut block, &mut out, &mut said);
    (out, said)
}

/// Milestone 509 (tentative number): a kept folder whose plan names a resource but whose
/// commands never call hydo-drive (the first `--auto` found only a SQL database, and a person
/// added a `resource` to the plan, as its last line says) gets the commands and the check that
/// drive the plan. Before, `--auto` kept the folder as it was, the run passed without one write
/// of the plan, and a coding agent searched hydo's binary for the commands' names.
/// `have` holds the folder's `workload/` and `checks/` files as (relative path, text); the
/// result holds the files to write, with a new `hydo.yaml` when it lacked the check.
pub fn complete_drive(plan: &str, yaml: &str, have: &[(String, String)]) -> Vec<(String, String)> {
    if !plan_has_resource(plan) {
        return Vec::new();
    }
    let calls = |t: &str| {
        t.lines()
            .any(|l| !l.trim_start().starts_with('#') && l.contains("hydo-drive "))
    };
    if have.iter().any(|(_, t)| calls(t)) {
        return Vec::new();
    }
    let ops = PlanOps::of(plan);
    let replicas = plan.lines().any(|l| l.trim_start().starts_with("replica "));
    let mut out: Vec<(String, String)> = drive_files(&ops, replicas)
        .into_iter()
        .filter(|(p, _)| !have.iter().any(|(h, _)| h == p))
        .collect();
    if !yaml.contains("history: drive") {
        let mut lines: Vec<String> = yaml.lines().map(str::to_string).collect();
        match lines.iter().position(|l| l.starts_with("checks:")) {
            Some(i)
                if lines[i]["checks:".len()..].trim().is_empty()
                    || lines[i]["checks:".len()..].trim_start().starts_with('#') =>
            {
                lines.insert(i + 1, drive_check_item(ops.retries).trim_end().to_string());
            }
            Some(_) => return out, // `checks: []` or a flow list: a person's own form, left alone
            None => {
                lines.push("checks:".to_string());
                lines.push(drive_check_item(ops.retries).trim_end().to_string());
            }
        }
        let mut t = lines.join("\n");
        t.push('\n');
        out.push(("hydo.yaml".to_string(), t));
    }
    out
}

/// Writes the plan and the files into the hydo/ folder, and the new hydo.yaml.
pub fn write(g: &Generated, hydo_dir: &Path) -> Result<(), String> {
    let put = |rel: &str, text: &str, exec: bool| -> Result<(), String> {
        let p = hydo_dir.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        #[cfg(unix)]
        if exec {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
        }
        let _ = exec;
        Ok(())
    };
    put("workload/helper_drive.conf", &g.plan, false)?;
    for (p, t) in &g.files {
        put(
            p,
            t,
            !(p.ends_with(".conf") || p.ends_with(".sql") || p.ends_with(".yaml")),
        )?;
    }
    put("hydo.yaml", &g.manifest, false)
}

/// Why `hydo onboard --auto` cannot start, in one line: a hydo/ folder that it did not write, or
/// nothing to import.
pub fn refuse_start(dir: &Path, had_hydo: bool, importable: bool) -> Option<String> {
    let ours = dir.join("hydo/workload/helper_drive.conf").is_file();
    if had_hydo && !ours {
        return Some(format!(
            "--auto starts only a new hydo/ folder, and {} has one that --auto did not write: move it away, or go on by hand (hydo guide workflow)",
            dir.display()
        ));
    }
    if !had_hydo && !importable {
        return Some(
            "--auto needs a Compose file or Kubernetes manifests to import (hydo onboard --compose FILE names one); without them, write hydo/hydo.yaml by hand (hydo init)".into(),
        );
    }
    None
}

/// The output of `hydo build hydo/hydo.yaml --check` in `dir` (its warnings and refusals).
fn build_check(dir: &Path) -> Option<String> {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hydo"));
    std::process::Command::new(&exe)
        .args(["build", "hydo/hydo.yaml", "--check"])
        .current_dir(dir)
        .output()
        .ok()
        .map(|o| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        })
}

/// One step of `--auto`: `hydo <args>` (or `sh <script>`) in `dir`, its output shown as it comes.
fn step(n: usize, of: usize, what: &str, dir: &Path, prog: &str, args: &[String]) -> (bool, f64) {
    step_env(n, of, what, dir, prog, args, &[])
}

/// [`step`] with more environment variables for the program (shown before its command).
fn step_env(
    n: usize,
    of: usize,
    what: &str,
    dir: &Path,
    prog: &str,
    args: &[String],
    env: &[(&str, &std::ffi::OsStr)],
) -> (bool, f64) {
    let shown: Vec<String> = args
        .iter()
        .map(|a| {
            if a.contains(' ') {
                format!("'{a}'")
            } else {
                a.clone()
            }
        })
        .collect();
    let vars: String = env
        .iter()
        .map(|(k, v)| format!("{k}={} ", v.to_string_lossy()))
        .collect();
    println!(
        "hydo: auto: step {n} of {of}, {what}: {vars}{} {}",
        if prog == "sh" { "sh" } else { "hydo" },
        shown.join(" ")
    );
    let t = std::time::Instant::now();
    let exe = if prog == "sh" {
        PathBuf::from("sh")
    } else {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hydo"))
    };
    let ok = std::process::Command::new(exe)
        .args(args)
        .envs(env.iter().copied())
        .current_dir(dir)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let secs = t.elapsed().as_secs_f64();
    println!("hydo: auto: step {n} of {of} took {secs:.0} s");
    (ok, secs)
}

/// The `hydo-drive: plan:` lines that a run's files hold: what a person must fix in the plan.
///
/// Milestone 449: each once, as one line of words. The same line is in several files: the
/// console, the control transcript's note (a JSON string), the agent's answer to a read of the
/// driver's output (a JSON string with `\r\n`), and the console's text cut at the first line
/// break of the server's answer. Before, `--auto` printed all four, three with the JSON around
/// them (campaign O, Wiki.js and Nextcloud). A JSON file's strings are read as text, every line
/// break inside the line becomes ` | `, and a line that only begins another is left out.
fn plan_lines(out: &Path) -> Vec<String> {
    const MARK: &str = "hydo-drive: plan: ";
    let mut files = Vec::new();
    files_under(out, 3, &mut files);
    files.sort();
    let mut texts: Vec<String> = Vec::new();
    fn strings(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
            Value::Object(m) => m.values().for_each(|x| strings(x, out)),
            _ => {}
        }
    }
    for f in files {
        if std::fs::metadata(&f)
            .map(|m| m.len() > 64 << 20)
            .unwrap_or(true)
        {
            continue;
        }
        let Ok(b) = std::fs::read(&f) else { continue };
        let text = String::from_utf8_lossy(&b);
        if !text.contains(MARK) {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            strings(&v, &mut texts);
            continue;
        }
        for l in text.lines() {
            match serde_json::from_str::<Value>(l) {
                Ok(v) if v.is_object() || v.is_array() => strings(&v, &mut texts),
                _ => texts.push(l.to_string()),
            }
        }
    }
    let mut v: Vec<String> = Vec::new();
    for t in texts {
        let Some(k) = t.find(MARK) else { continue };
        let one = t[k..]
            .replace("\r\n", "\n")
            .split(['\n', '\r'])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        if !v.contains(&one) {
            v.push(one);
        }
    }
    // a line cut at a line break is the start of the whole one
    let all = v.clone();
    v.retain(|a| !all.iter().any(|b| b != a && b.starts_with(a.as_str())));
    v
}

/// The description of a plan whose writes go through hydo-drive ([`rewrite`]).
const DESC_DRIVE: &str = "every acknowledged write of hydo-drive is read back after kills, pauses, network faults, power cuts, clock steps and disk faults";

/// The description of a plan that writes only through hydo-sql ([`rewrite`]).
const DESC_SQL: &str = "hydo-sql's acknowledged writes to the database are read back after kills, pauses, network faults, power cuts, clock steps and disk faults; no workload writes through the application's own API yet (hydo/workload/helper_drive.conf has no resource)";

/// Milestone 540 (tentative number): the description of a folder without a workload.
const DESC_NONE: &str = "the services start, stay ready and log no errors through kills, pauses, network faults, power cuts, clock steps and disk faults; no workload writes to the system yet (hydo/workload/helper_drive.conf has no resource)";

/// Milestone 540 (tentative number): the `workload.run` of a folder without test commands.
const NO_WORKLOAD_RUN: &str = "  run: \"sleep $((HYDO_TO - HYDO_FROM))\"   # hydo onboard --auto: no workload writes yet; one second of the services' own work per step, the faults between the steps";

/// Milestone 540 (tentative number): what `--auto` says when its first run passed without a
/// workload of its own.
pub const NO_WORKLOAD: &str = "no workload writes to the system: the runs check that the services start, stay ready, come back after each fault and log no errors, and no acknowledged write is read back. To test the system's writes, add a `resource` with its `write` and `read` lines to hydo/workload/helper_drive.conf (the commented lines there say what the app refused; hydo/onboard/MANIFEST.md, \"A client without code\"), then run `hydo onboard --auto` again";

/// Milestone 551 (tentative number): what `--auto` says when its run passed while no write went
/// through the app's own API, but the folder has other workloads: hydo-sql's writes to the
/// database, or a resource of a store beside the app. Easy!Appointments' first run passed with
/// hydo-sql's writes to MySQL and a readiness check `nc -z`, and no request ever reached the app
/// (bug campaign X). The app is each service with a port that is no known store and no one-shot
/// job; a resource of the plan writes through its API when the resource names it (`service`) or
/// its address. None when a resource writes through an app's API, when no service is an app, or
/// when the folder has no workload at all ([`NO_WORKLOAD`] says that).
pub fn app_untested(manifest: &str, plan: &str, sql: bool) -> Option<String> {
    let svcs = services(manifest).ok()?;
    let store = |s: &Svc| {
        let n = image_name(&s.image);
        INFRA.iter().any(|i| n.contains(i)) || REDIS_IMAGES.iter().any(|i| n.contains(i))
    };
    let apps: Vec<&Svc> = svcs
        .iter()
        .filter(|s| s.port.is_some() && !s.job && !store(s))
        .collect();
    if apps.is_empty() {
        return None;
    }
    // the plan's resources: (kind, address, service)
    let mut res: Vec<(String, String, String)> = Vec::new();
    for l in plan.lines() {
        if let Some(r) = l.strip_prefix("resource ") {
            let w: Vec<&str> = r.split_whitespace().collect();
            res.push((
                w.get(1).unwrap_or(&"").to_string(),
                w.get(2).unwrap_or(&"").to_string(),
                String::new(),
            ));
        } else if let (Some(last), Some(n)) = (res.last_mut(), l.trim().strip_prefix("service ")) {
            if l.starts_with(' ') {
                last.2 = n.trim().to_string();
            }
        }
    }
    let writes_app = res.iter().any(|(_, addr, svc)| {
        apps.iter().any(|a| {
            a.name == *svc
                || a.addr
                    .as_deref()
                    .is_some_and(|x| addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(addr) == x)
        })
    });
    if writes_app || (res.is_empty() && !sql) {
        return None;
    }
    let mut to: Vec<String> = Vec::new();
    if sql {
        to.push("the database, through hydo-sql".into());
    }
    for (kind, _, svc) in &res {
        let who = if svc.is_empty() { "a store" } else { svc };
        to.push(format!("{who} by its own protocol ({kind})"));
    }
    let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    let ready = hydo_manifest::yaml::parse_yaml(manifest, "hydo.yaml").ok();
    let tcp: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| {
            ready
                .as_ref()
                .and_then(|v| v["services"].as_array())
                .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(n)))
                .and_then(|x| x["ready"].as_str())
                .is_some_and(|r| r.trim_start().starts_with("nc ") || r.contains(" nc -z"))
        })
        .collect();
    let ready_s = if tcp.is_empty() {
        String::new()
    } else {
        format!(
            " The readiness check of {} is a TCP connect to its port (`nc -z`), which passes as soon as the port opens, also when the app cannot serve a request.",
            tcp.join(", ")
        )
    };
    Some(format!(
        "no write through the app's own API: the workload writes only to {}, so no request of the runs reached the code of {}, and no write that the app acknowledged is read back.{ready_s} hydo/workload/helper_drive.conf says in its comments why the app's write was left out. To test the app, give it a `resource` with its `write` and `read` lines there (hydo/onboard/MANIFEST.md, \"A client without code\"), then run `hydo onboard --auto` again",
        and_list(&to),
        names.join(", ")
    ))
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a run of `--auto` that passed did not test, for its last line: [`NO_WORKLOAD`] for a
/// folder without a workload (Milestone 540), [`app_untested`] for one that writes only beside
/// the app (Milestone 551). None when the plan writes through the app's own API.
fn untested(hydo: &Path) -> Option<String> {
    if !folder_has_commands(hydo) {
        return Some(NO_WORKLOAD.to_string());
    }
    // a command of a person's own (a client of the app) may write through the app; a SQL check
    // (`checks/*.sql`, hydo sql-gen's `final_sql_no_negative_balance.sql`) only reads the database
    let own = ["workload", "checks"].iter().any(|d| {
        std::fs::read_dir(hydo.join(d))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                is_command(&format!("{d}/{n}")) && !n.ends_with(".sql")
            })
            .any(|e| {
                let t = std::fs::read_to_string(e.path()).unwrap_or_default();
                !t.contains("hydo-drive") && !t.contains("hydo-sql")
            })
    });
    if own {
        return None;
    }
    let manifest = std::fs::read_to_string(hydo.join("hydo.yaml")).ok()?;
    let plan = std::fs::read_to_string(hydo.join("workload/helper_drive.conf")).unwrap_or_default();
    app_untested(
        &manifest,
        &plan,
        hydo.join("workload/helper_sql.conf").is_file(),
    )
}

/// Milestone 540 (tentative number): the resources that a failed run's `hydo-drive: plan:`
/// lines name ([`plan_lines`]), each with what the app answered: (`r0`, `the write failed: POST
/// /api/v2/links/report: 400 {...}`). A sign-in that no login passed, a `setup` line, the trial
/// write and its read-back all name their resource the same way.
fn refused_resources(lines: &[String]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for l in lines {
        let Some(rest) = l.split("plan: resource ").nth(1) else {
            continue;
        };
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if id.is_empty() || v.iter().any(|(x, _)| *x == id) {
            continue;
        }
        let after = &rest[id.len()..];
        // `(10.89.0.11:3000): why` or `: why`
        let why = match after.find("): ") {
            Some(k) if after.starts_with(" (") => &after[k + 3..],
            _ => after.trim_start_matches(':'),
        };
        let mut why = why.trim().to_string();
        for cut in [
            " (the whole output:",
            "; the guessed `write`",
            "; `write`, `sid` or `read` line",
            "; fix its `",
        ] {
            if let Some(k) = why.find(cut) {
                why.truncate(k);
            }
        }
        // a line read from a JSON string keeps its quotes escaped
        let why: String = why.replace("\\\"", "\"").chars().take(240).collect();
        v.push((id, why.trim().to_string()));
    }
    v
}

/// Milestone 540 (tentative number): the plan with resource `id` left out: its lines become
/// comments, after one that says why, so a person can fix the line that the app refused and take
/// the `#` away. `None` when the plan has no such resource.
pub fn leave_out(plan: &str, id: &str, why: &str) -> Option<String> {
    let head = format!("resource {id} ");
    let lines: Vec<&str> = plan.lines().collect();
    let start = lines.iter().position(|l| l.starts_with(&head))?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| !(l.starts_with(' ') || l.starts_with('\t')))
        .map_or(lines.len(), |k| start + 1 + k);
    let mut out: Vec<String> = lines[..start].iter().map(|l| l.to_string()).collect();
    out.push(format!(
        "# hydo onboard --auto left this resource out: in the run without faults the app refused it ({}). Fix the line that the answer names, take the # signs away, and run `hydo onboard --auto` again",
        why.replace('\n', " ")
    ));
    for l in &lines[start..end] {
        out.push(format!("# {l}"));
    }
    out.extend(lines[end..].iter().map(|l| l.to_string()));
    let mut t = out.join("\n");
    t.push('\n');
    Some(t)
}

/// A workload or check file that runs hydo-drive with its plan (`hydo-drive ready`, a readiness
/// probe, needs no plan).
fn calls_drive_plan(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim_start();
        !l.starts_with('#')
            && l.split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|w| w[0] == "hydo-drive" && w[1] != "ready")
    })
}

/// A file of `workload/` or `checks/` that runs (not a `helper_*.conf` plan).
fn is_command(p: &str) -> bool {
    (p.starts_with("workload/") || p.starts_with("checks/")) && !p.ends_with(".conf")
}

/// Milestone 540 (tentative number): a folder whose plan has no resource left: the files of
/// `workload/` and `checks/` that run hydo-drive with its plan (`have`: relative path and text)
/// are to go, and the manifest loses the check of hydo-drive's writes. When no other command is
/// left (no hydo-sql either), it loses its `test:` block too, and the description says that the
/// runs check the services only. Returns the new manifest, the files to remove, and whether a
/// command is left.
pub fn without_drive(yaml: &str, have: &[(String, String)]) -> (String, Vec<String>, bool) {
    let gone: Vec<String> = have
        .iter()
        .filter(|(p, t)| is_command(p) && calls_drive_plan(t))
        .map(|(p, _)| p.clone())
        .collect();
    let left = have.iter().any(|(p, _)| is_command(p) && !gone.contains(p));
    let t = yaml.replace(DRIVE_CHECK_ITEM, "");
    let lines: Vec<&str> = t.lines().collect();
    let mut out: Vec<&str> = Vec::new();
    let mut skip = false;
    for (i, l) in lines.iter().enumerate() {
        if skip {
            if l.starts_with(' ') || l.trim().is_empty() {
                continue;
            }
            skip = false;
        }
        // a `checks:` key that held only the drive's check
        if *l == "checks:" {
            let next = lines[i + 1..].iter().find(|x| !x.trim().is_empty());
            if next.is_none_or(|x| !x.starts_with(' ')) {
                continue;
            }
        }
        if !left && l.starts_with("test:") {
            skip = true;
            continue;
        }
        out.push(l);
        // without test commands the workload needs `run:`, which the import's placeholder
        // was: one second of the services' own work per step, the faults between the steps
        let has_run = lines[i + 1..]
            .iter()
            .take_while(|x| x.starts_with(' ') || x.trim().is_empty())
            .any(|x| x.trim_start().starts_with("run:"));
        if !left && *l == "workload:" && !has_run {
            out.push(NO_WORKLOAD_RUN);
        }
    }
    let mut t = out.join("\n");
    t.push('\n');
    // a build needs an invariant or a check: without a workload, each service with a port
    // answers on it within 180 s after the faults end
    if !left && !t.lines().any(|l| l.starts_with("invariants:")) {
        t.push_str(&services_answer(&t, "no workload writes yet"));
    }
    let t = if left {
        t.replace(DESC_DRIVE, DESC_SQL)
    } else {
        t.replace(DESC_DRIVE, DESC_NONE)
            .replace(DESC_SQL, DESC_NONE)
    };
    (t, gone, left)
}

/// A folder has a command of `workload/` or `checks/` (Milestone 540, tentative number).
fn folder_has_commands(hydo: &Path) -> bool {
    ["workload", "checks"].iter().any(|d| {
        std::fs::read_dir(hydo.join(d))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| is_command(&format!("{d}/{}", e.file_name().to_string_lossy())))
    })
}

/// [`without_drive`] on the folder `hydo`: removes the files and writes the manifest. Returns
/// whether a workload command or a check is left.
fn strip_drive(hydo: &Path) -> Result<bool, String> {
    let mut have = Vec::new();
    for d in ["workload", "checks"] {
        for e in std::fs::read_dir(hydo.join(d))
            .into_iter()
            .flatten()
            .flatten()
        {
            let rel = format!("{d}/{}", e.file_name().to_string_lossy());
            have.push((rel, std::fs::read_to_string(e.path()).unwrap_or_default()));
        }
    }
    let y = hydo.join("hydo.yaml");
    let yaml = std::fs::read_to_string(&y).map_err(|e| format!("{}: {e}", y.display()))?;
    let (t, gone, left) = without_drive(&yaml, &have);
    for g in &gone {
        let p = hydo.join(g);
        std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    if t != yaml {
        std::fs::write(&y, t).map_err(|e| format!("{}: {e}", y.display()))?;
    }
    Ok(left)
}

/// The text of a run's logs (its console and the services' logs, the first MiB of each).
fn run_logs(out: &Path) -> String {
    let mut files = Vec::new();
    files_under(out, 4, &mut files);
    files.sort();
    let mut t = String::new();
    for f in files {
        let n = f.to_string_lossy().to_string();
        if !(n.ends_with(".log") || n.ends_with(".txt")) {
            continue;
        }
        if let Ok(b) = std::fs::read(&f) {
            t.push_str(&String::from_utf8_lossy(&b[..b.len().min(1 << 20)]));
            t.push('\n');
        }
    }
    t
}

fn json_at(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

/// The number that follows `after` in `text`.
fn num_after(text: &str, after: &str) -> Option<u64> {
    let i = text.find(after)? + after.len();
    let d: String = text[i..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    d.parse().ok()
}

/// Milestone 427: a disk that `hydo build --check` refuses as larger than the engine maps (n8n's
/// image of 1.6 GiB beside the importer's data disk of 1536 MiB) gets a smaller data disk, down to
/// 256 MiB, and then a root partition of at least 1.08 times its content (the Paperless-ngx
/// example's measure) instead of the build's 1.3 times. Some((the new hydo.yaml, what changed)),
/// or None when the refusal is another one or no such fit is enough.
pub fn fit_disk(text: &str, refusal: &str) -> Option<(String, String)> {
    let total = num_after(refusal, "the disk would be about ")?;
    let max = num_after(refusal, "more than the ")?;
    let data = num_after(refusal, "data.size_mib ")?;
    if total <= max {
        return None;
    }
    // the sizes are estimates: 32 MiB more than the excess
    let need = total - max + 32;
    let new_data = data.saturating_sub(need.div_ceil(256) * 256).max(256);
    let rest = need.saturating_sub(data - new_data);
    let mut root = None;
    if rest > 0 {
        let rmib = num_after(refusal, "the root partition of ")?;
        let content = num_after(refusal, "times its content of about ")?;
        let new_root = (rmib.checked_sub(rest)? / 16) * 16;
        if new_root * 100 < content * 108 {
            return None;
        }
        root = Some(new_root);
    }
    let di = text.find("\ndata:\n")? + "\ndata:\n".len();
    let line = format!("  size_mib: {data}");
    if !text[di..].starts_with(&line) {
        return None;
    }
    let end = di + text[di..].find('\n')?;
    let mut out = format!(
        "{}  size_mib: {new_data}   # the data disk: every volume lives here (the fault target); smaller than the import's {data}, for the disk that hvx maps{}",
        &text[..di],
        &text[end..]
    );
    let mut said = format!("data.size_mib {data} -> {new_data}");
    if let Some(r) = root {
        let l = format!(
            "  size_mib: {r}   # at least 1.08 times the content: the build's 1.3 times would pass the disk that hvx maps\n"
        );
        match out.find("\nroot:\n") {
            Some(i) => out.insert_str(i + "\nroot:\n".len(), &l),
            None => out.push_str(&format!("\nroot:\n{l}")),
        }
        said.push_str(&format!(", root.size_mib {r}"));
    }
    Some((
        out,
        format!("the disk would be about {total} MiB, more than the {max} MiB that hvx maps: {said} in hydo/hydo.yaml"),
    ))
}

/// Milestone 443 (tentative number): on the Mac engine the root lives in the guest's RAM, and the
/// import's `guest.ram_mib` counts only the services and the kernel. When `hydo build --check`
/// says that the root does not fit (`On the Mac engine the root lives there`), `guest.ram_mib`
/// becomes the larger of what the root needs to unpack at boot
/// ([`hydo_build::oci::ram_for_initramfs`], without the sharing of `root.share_images` that the
/// check may propose) and the import's value with the unpacked root on top, rounded up to 256 MiB
/// and at most `hydo_manifest::RAM_MIB_MAX`. Milestone 451 (tentative number): a root that does
/// not fit even at the most RAM goes on the image's disk (`guest.root: disk`, Milestone 284) and
/// `guest.ram_mib` stays. Some((the new hydo.yaml, what changed)), or None when the check says
/// nothing of it, `guest.root` is set already, or hydo.yaml has no `ram_mib:` line under `guest:`.
pub fn fit_ram(text: &str, check: &str) -> Option<(String, String)> {
    let line = check
        .lines()
        .find(|l| l.contains("the Mac engine the root lives there"))?;
    let unpacked = num_after(line, "the whole root about ")
        .or_else(|| num_after(line, "the root takes about "))?;
    let zipped = num_after(line, "the compressed root, about ")?;
    // from the newline that ends `guest:`
    let gi = text.find("\nguest:\n")? + "\nguest:".len();
    let rel = text[gi..].find("\n  ram_mib: ")?;
    // the line must still be inside the guest: block (indented)
    if text[gi..gi + rel]
        .lines()
        .any(|l| !l.starts_with(' ') && !l.is_empty())
    {
        return None;
    }
    let li = gi + rel + 1;
    let old = num_after(&text[li..], "  ram_mib: ")?;
    let le = li + text[li..].find('\n').unwrap_or(text.len() - li);
    let max = hydo_manifest::RAM_MIB_MAX as u64;
    let boot = hydo_build::oci::ram_for_initramfs(unpacked, zipped);
    if boot > max {
        // Milestone 451 (tentative number): the root does not fit even at the most RAM; the
        // Mac engine then keeps it on the image's disk, as the x86_64 engines always do
        let out = with_root_disk(
            text,
            &format!("about {unpacked} MiB unpacked, more than guest RAM holds even at {max} MiB (hydo build --check)"),
        )?;
        return Some((
            out,
            format!(
                "the root takes about {unpacked} MiB, more than the Mac engine's guest RAM holds even at {max} MiB: guest.root: disk in hydo/hydo.yaml"
            ),
        ));
    }
    let total = (old + unpacked).div_ceil(256) * 256;
    let ram = boot.max(total.min(max));
    if ram <= old {
        return None;
    }
    let out = format!(
        "{}  ram_mib: {ram}   # the import's {old} MiB for the services and the kernel, and the root: on the Mac engine it lives in guest RAM (about {unpacked} MiB unpacked, {zipped} MiB compressed at boot; hydo build --check)\n{}",
        &text[..li],
        text[le..].strip_prefix('\n').unwrap_or(&text[le..])
    );
    Some((
        out,
        format!(
            "the root takes about {unpacked} MiB of the guest's RAM on the Mac engine: guest.ram_mib {old} -> {ram} in hydo/hydo.yaml"
        ),
    ))
}

/// Milestone 489 (tentative number): `guest.clock_jitter: true` with the comment `why` in a
/// manifest that has no `clock_jitter:` under `guest:`: the line goes first in the `guest:`
/// block, or a new block goes before `services:` (at the end without one). None when the key is
/// there, true or false: a person's choice stays.
pub fn set_clock_jitter(text: &str, why: &str) -> Option<String> {
    set_guest_key(text, "clock_jitter", "true", why)
}

/// A line `<key>: <value>   # <why>` at the top of hydo.yaml's `guest:` block (made when it is
/// missing). None when the block has the key already or is written in flow style.
pub fn set_guest_key(text: &str, key: &str, value: &str, why: &str) -> Option<String> {
    let line = format!("  {key}: {value}   # {why}\n");
    if let Some(gi) = text
        .find("\nguest:\n")
        .map(|i| i + 1)
        .or_else(|| text.starts_with("guest:\n").then_some(0))
    {
        let body = gi + "guest:\n".len();
        // the block's lines: indented or empty
        let block_end = text[body..]
            .split_inclusive('\n')
            .take_while(|l| l.starts_with(' ') || l.trim().is_empty() || l.starts_with('#'))
            .map(str::len)
            .sum::<usize>()
            + body;
        if text[body..block_end]
            .lines()
            .any(|l| l.trim_start().starts_with(&format!("{key}:")))
        {
            return None;
        }
        return Some(format!("{}{line}{}", &text[..body], &text[body..]));
    }
    if text.lines().any(|l| l.starts_with("guest:")) {
        // `guest: {...}` in flow style: not edited
        return None;
    }
    let block = format!("guest:\n{line}\n");
    match text.find("\nservices:") {
        Some(i) => Some(format!("{}{block}{}", &text[..i + 1], &text[i + 1..])),
        None => {
            let sep = if text.ends_with('\n') { "\n" } else { "\n\n" };
            Some(format!("{text}{sep}{}", &block[..block.len() - 1]))
        }
    }
}

/// Milestone 489 (tentative number): [`set_clock_jitter`] when `hydo build --check` (`check`,
/// its output) named a program that gathers entropy from the clock. Some((the new hydo.yaml,
/// what changed)).
pub fn clock_jitter_from_check(text: &str, check: &str) -> Option<(String, String)> {
    let line = check
        .lines()
        .find(|l| l.contains(hydo_build::entropy::MARK))?;
    let first = hydo_build::entropy::first_of_warning(line)?;
    let out = set_clock_jitter(text, &hydo_build::entropy::comment(&first))?;
    Some((
        out,
        format!(
            "{first}, a program that gathers entropy from the clock: guest.clock_jitter: true in hydo/hydo.yaml, so that each read of the guest's clock moves it by a seeded amount"
        ),
    ))
}

/// Milestone 452 (tentative number): the import's `guest.ram_mib` is a guess, and a restart
/// needs its service's room again. Twenty's server and worker took about 2,000 MiB in the run
/// without faults, beside an import's 1,280 MiB for all services: the clean run passed in a
/// guest that paged its programs in and out, and every restart of the server after a kill
/// waited more than 650 guest seconds with no connection to Redis (Milestone 445, open item
/// 245). After a run without faults that passed, the services' resident memory
/// (`resources.json`, the largest sum of one account) decides: the services need it and half
/// more, and 256 MiB for the kernel. At the `first` measure, a sum above three quarters of their
/// room was squeezed by the guest itself, so their room at least doubles. The room is `guest.ram_mib`,
/// or on the Mac the import's share that [`fit_ram`]'s comment names (the root takes the rest).
/// Some((the new hydo.yaml, what changed)) when the room grows; None when it fits, at
/// `hydo_manifest::RAM_MIB_MAX`, or without a `ram_mib:` line under `guest:`.
pub fn fit_services_ram(text: &str, resources: &Value, first: bool) -> Option<(String, String)> {
    grow_services_ram(text, Some(services_rss(resources)?), first, "")
}

/// The mark of a `guest.ram_mib` that [`lower_ram`] wrote: a run that then starves raises it again
/// ([`ram_after_starved`]).
const LOWERED: &str = "hydo onboard --auto: lowered from ";

/// Milestone 487 (tentative number): a new manifest's `guest.ram_mib` far above what the guest
/// used in the run without faults goes down to [`crate::ramfit`]'s suggestion before the first
/// exploration, so that every run boots and restores less RAM and the explorer runs more workers
/// (on the Mac one run of MySQL took 36 s at 1,024 MiB and 50 s at 3,072 MiB, and a worker counts
/// twice its guest's RAM). `resources` is the run's `resources.json`, whose accounts read the
/// guest's memory, and `root` the image's archive (unpacked MiB, compressed MiB) when its root is
/// an initramfs. The services keep the room that [`fit_services_ram`] asks for after the same run,
/// so a lowered guest is not raised again by it. Some((the new hydo.yaml, what changed)) when the
/// guest is far above ([`crate::ramfit::far_above`]); None otherwise or without a `ram_mib:` line
/// under `guest:`. Only `hydo onboard --auto` of a new manifest calls it: a new size changes
/// every fingerprint.
pub fn lower_ram(
    text: &str,
    resources: &Value,
    root: Option<(u64, u64)>,
) -> Option<(String, String)> {
    let gi = text.find("\nguest:\n")? + "\nguest:".len();
    let rel = text[gi..].find("\n  ram_mib: ")?;
    if text[gi..gi + rel]
        .lines()
        .any(|l| !l.starts_with(' ') && !l.is_empty())
    {
        return None;
    }
    let li = gi + rel + 1;
    let le = li + text[li..].find('\n').unwrap_or(text.len() - li);
    let line = &text[li..le];
    let ram = num_after(line, "  ram_mib: ")?;
    let f = crate::ramfit::from_accounts(ram, [resources], root)?;
    // the services' room after the change (fit_services_ram's rule): the import's share on the
    // Mac, else the whole guest
    const SHARE: &str = " MiB for the services and the kernel";
    let room = line
        .find(SHARE)
        .filter(|_| !line.contains("# a guess:"))
        .and_then(|e| {
            let s = line[..e].rfind(|c: char| !c.is_ascii_digit())? + 1;
            line[s..e].parse::<u64>().ok()
        })
        .unwrap_or(ram);
    let services = services_rss(resources)
        .map(|rss| (rss * 3 / 2 + 256).div_ceil(256) * 256)
        .unwrap_or(0);
    let new = f
        .ram
        .max(ram.saturating_sub(room.saturating_sub(services)))
        .div_ceil(256)
        * 256;
    let g = crate::ramfit::RamFit { ram: new, ..f };
    if !crate::ramfit::far_above(ram, &g) {
        return None;
    }
    let new_room = room - (ram - new);
    let new_line = format!(
        "  ram_mib: {new}   # {new_room}{SHARE} ({LOWERED}{ram}: the guest used {} MiB in the run \
         without faults; a smaller guest makes each run faster)",
        f.used
    );
    let said = format!(
        "the guest used about {} MiB of its {ram} MiB in the run without faults: guest.ram_mib \
         {ram} -> {new} in hydo/hydo.yaml before any fingerprint is recorded, so that each run \
         boots and restores less RAM and the exploration runs more workers; the image and the \
         run once more",
        f.used
    );
    Some((format!("{}{new_line}{}", &text[..li], &text[le..]), said))
}

/// [`lower_ram`] after the run in `dir` (its `resources.json` and its image's archive).
pub fn lower_ram_after(manifest: &str, dir: &Path) -> Option<(String, String)> {
    let res = json_at(&dir.join("resources.json"))?;
    let image = json_at(&dir.join("result.json"))
        .and_then(|r| r["image"]["path"].as_str().map(PathBuf::from));
    let root = image.as_deref().and_then(crate::ramfit::initramfs_sizes);
    lower_ram(manifest, &res, root)
}

/// Milestone 452 (tentative number): a run without faults that the Mac or KVM engine ended as a
/// SPIN while the services' RAM was the import's guess. A guest out of memory reclaims pages in
/// a kernel loop without VM exits: Twenty's run without faults ended so at the import's 1,280
/// MiB on KVM after 2,024 s, and Twenty's kill run on the Mac at that RAM after 106 s. The
/// services' room doubles ([`fit_services_ram`] with a measure that fills it), once: the next
/// run without faults measures them. None when the line is not the import's guess.
///
/// Milestone 472 (tentative number): the same for a verdict `verdict` of the engine's exit budget
/// used up. At the import's 1,280 MiB on KVM the kernel's out-of-memory killer ended Twenty's
/// server, and the guest then made 50 million exits in 994 s of the workload phase, 43 million of
/// them reads of the clock, until the engine ended the run. None for another verdict.
pub fn ram_after_starved(text: &str, verdict: &str) -> Option<(String, String)> {
    let how = if verdict.contains("SPIN") {
        "ended as a SPIN"
    } else if verdict.contains("exit budget exhausted") {
        "used up the engine's exit budget"
    } else {
        return None;
    };
    // the import's guess, or on the Mac fit_ram's line that names the import's share
    text.lines()
        .find(|l| l.starts_with("  ram_mib: "))
        .filter(|l| {
            l.contains("# a guess:") || l.contains("the import's ") || l.contains(LOWERED)
        })?;
    grow_services_ram(text, None, true, how)
}

/// Milestone 472 (tentative number): whether `hydo onboard --auto` raises `guest.ram_mib` after
/// the failed run without faults whose verdict is `verdict` ([`ram_after_starved`]), so that the
/// run's diagnosis need not replay it.
pub fn ram_first(manifest: &str, verdict: &str) -> bool {
    ram_after_starved(manifest, verdict).is_some()
}

/// The largest sum of the services' resident memory of one account of `resources.json`, in MiB.
fn services_rss(resources: &Value) -> Option<u64> {
    let rss_kib = resources["accounts"]
        .as_array()?
        .iter()
        .map(|a| {
            a["services"]
                .as_array()
                .map(|s| s.iter().filter_map(|x| x["rss_kib"].as_u64()).sum::<u64>())
                .unwrap_or(0)
        })
        .max()?;
    Some(rss_kib.div_ceil(1024))
}

/// [`fit_services_ram`]'s rule for a measure of `rss` MiB, or for a run that ended as a SPIN
/// (None: the services filled their room).
fn grow_services_ram(
    text: &str,
    rss: Option<u64>,
    first: bool,
    how: &str,
) -> Option<(String, String)> {
    let gi = text.find("\nguest:\n")? + "\nguest:".len();
    let rel = text[gi..].find("\n  ram_mib: ")?;
    if text[gi..gi + rel]
        .lines()
        .any(|l| !l.starts_with(' ') && !l.is_empty())
    {
        return None;
    }
    let li = gi + rel + 1;
    let le = li + text[li..].find('\n').unwrap_or(text.len() - li);
    let line = &text[li..le];
    let ram = num_after(line, "  ram_mib: ")?;
    const SHARE: &str = " MiB for the services and the kernel";
    // the services' share of guest RAM named in the comment (the Mac's root takes the rest);
    // the import's own comment names its sum of the services' guesses, not a share
    let share = line
        .find(SHARE)
        .filter(|_| !line.contains("# a guess:"))
        .and_then(|e| {
            let s = line[..e].rfind(|c: char| !c.is_ascii_digit())? + 1;
            line[s..e].parse::<u64>().ok().map(|n| (s, e, n))
        });
    let room = share.map(|x| x.2).unwrap_or(ram);
    let spin = rss.is_none();
    let rss = rss.unwrap_or(room);
    let mut need = (rss * 3 / 2 + 256).div_ceil(256) * 256;
    if first && rss * 4 > room * 3 {
        need = need.max(room * 2);
    }
    if need <= room {
        return None;
    }
    let max = hydo_manifest::RAM_MIB_MAX as u64;
    let new_ram = (ram + (need - room)).min(max);
    if new_ram <= ram {
        return None;
    }
    let new_room = room + (new_ram - ram);
    let why = if spin {
        format!(
            "{new_room}{SHARE} (hydo onboard --auto: the run without faults {how}, as a \
             guest out of memory does on the Mac and KVM engines; it was {room})"
        )
    } else {
        format!(
            "{new_room}{SHARE} (hydo onboard --auto: the services used about {rss} MiB in the \
             run without faults, and a restart needs that room again; it was {room})"
        )
    };
    let new_line = match share {
        Some((s, e, _)) => {
            let head = line[..s].replacen(
                &format!("ram_mib: {ram}"),
                &format!("ram_mib: {new_ram}"),
                1,
            );
            let head = head.replace("the import's ", "");
            // an earlier raise's reason goes: the new one names the value it replaces
            let mut tail = &line[e + SHARE.len()..];
            if let Some(rest) = tail.strip_prefix(" (hydo onboard --auto: ") {
                tail = rest.find(')').map(|i| &rest[i + 1..]).unwrap_or("");
            }
            format!("{head}{why}{tail}")
        }
        None => format!("  ram_mib: {new_ram}   # {why}"),
    };
    let said = if spin {
        format!(
            "the run {how}, which a guest out of memory gives on the Mac and KVM engines, with \
             the import's guess of guest RAM: guest.ram_mib {ram} -> {new_ram} in \
             hydo/hydo.yaml, and the image and the run once more"
        )
    } else {
        format!(
            "the services used about {rss} MiB of guest RAM in the run without faults, more than \
             their {room} MiB leave for a restart: guest.ram_mib {ram} -> {new_ram} in \
             hydo/hydo.yaml, and the image and the run once more"
        )
    };
    Some((format!("{}{new_line}{}", &text[..li], &text[le..]), said))
}

/// Milestone 451 (tentative number): `guest.root: disk` (the root on the image's disk, Milestone
/// 284) under `guest:` of a manifest's text, with `why` in its comment. None without a `guest:`
/// block or with `guest.root` set already.
pub fn with_root_disk(text: &str, why: &str) -> Option<String> {
    let gi = text.find("\nguest:\n")? + "\nguest:".len();
    if text[gi + 1..]
        .lines()
        .take_while(|l| l.starts_with(' ') || l.is_empty())
        .any(|l| l.trim_start().starts_with("root:"))
    {
        return None;
    }
    Some(format!(
        "{}  root: disk   # the root on the image's disk: {why}\n{}",
        &text[..gi + 1],
        &text[gi + 1..]
    ))
}

/// Milestone 445 (tentative number): what `--auto` says when the disk is larger than hvx maps
/// and a smaller data disk and root are not enough (Windmill's): the services that it may leave
/// out, largest first: each one that no other service waits for (`depends_on`), that the plan
/// does not drive, and whose tree no kept service shares. None when there is none.
pub fn disk_advice(manifest: &str, plan: &str, refusal: &str) -> Option<String> {
    // each service's `depends_on`
    let mut deps: Vec<(String, Vec<String>)> = Vec::new();
    for l in manifest.lines() {
        if let Some(n) = l.strip_prefix("  - name: ") {
            deps.push((n.trim().to_string(), Vec::new()));
        } else if let (Some(v), Some(last)) = (l.strip_prefix("    depends_on: "), deps.last_mut())
        {
            last.1 = v
                .trim_matches(|c| c == '[' || c == ']' || c == ' ')
                .split(',')
                .map(|x| x.trim().trim_matches('"').to_string())
                .filter(|x| !x.is_empty())
                .collect();
        }
    }
    let driven: Vec<&str> = plan
        .lines()
        .filter_map(|l| l.trim().strip_prefix("service "))
        .map(str::trim)
        .collect();
    // the trees of the refusal: "a: 63 MiB", "a, b and c: one tree of 4133 MiB (...)", "a and
    // b: 471 MiB each"
    let content = refusal.split("times its content of about ").nth(1)?;
    let inner = content.split_once(": ")?.1;
    let inner = inner.split(", and hydo's own files").next()?;
    let mut trees: Vec<(Vec<String>, u64)> = Vec::new();
    for part in inner.split("; ") {
        let Some((names, size)) = part.rsplit_once(": ") else {
            continue;
        };
        let mib: u64 = size
            .trim_start_matches("one tree of ")
            .split(' ')
            .next()
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);
        let names: Vec<String> = names
            .replace(" and ", ", ")
            .split(", ")
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect();
        trees.push((names, mib));
    }
    let waited = |n: &str| deps.iter().any(|(_, d)| d.iter().any(|x| x == n));
    let mut out: Vec<(String, u64)> = Vec::new();
    for (names, mib) in &trees {
        let optional: Vec<&String> = names
            .iter()
            .filter(|n| !waited(n) && !driven.contains(&n.as_str()))
            .collect();
        // a tree that a kept service shares stays
        if optional.len() != names.len() {
            continue;
        }
        for n in optional {
            out.push((n.clone(), *mib));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    if out.is_empty() {
        return None;
    }
    Some(format!(
        "no other service waits for {} and the plan does not drive {}: if the test does not need {}, delete {} from hydo/hydo.yaml, then run `hydo onboard --auto` again (it keeps hydo/)",
        out.iter()
            .map(|(n, m)| format!("{n} ({m} MiB)"))
            .collect::<Vec<_>>()
            .join(", "),
        if out.len() == 1 { "it" } else { "them" },
        if out.len() == 1 { "it" } else { "them" },
        if out.len() == 1 { "its entry" } else { "their entries" },
    ))
}

/// Milestone 432 (tentative number): the folders that `hydo build --check` says an image's build
/// gives to the user that the service runs as (`services: <svc>: its image's build gives <path>
/// to the user ...`), each without a mount, get a tmpfs with the image's content in
/// `hydo/hydo.yaml`, as a person added one for Mastodon's `/opt/mastodon/tmp` (Milestone 430).
/// Returns the new text and one line per mount; None when there is nothing to add.
pub fn add_owned_mounts(text: &str, check: &str) -> Option<(String, Vec<String>)> {
    let mut out = text.to_string();
    let mut said = Vec::new();
    for l in check.lines() {
        let Some(rest) = l.split("services: ").nth(1) else {
            continue;
        };
        let Some((svc, why)) = rest.split_once(": ") else {
            continue;
        };
        let mut paths: Vec<&str> = Vec::new();
        for part in why.split("its image's build gives ").skip(1) {
            if let Some((p, _)) = part.split_once(" to the user ") {
                if p.starts_with('/') && !p.contains(char::is_whitespace) && !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
        // Milestone 463 (tentative number): the folder that the Rails server makes at its start
        // (Chatwoot's /app/tmp, which its image neither has nor gives to a user)
        let rails: Vec<&str> = why
            .split(hydo_build::oci_warn::RAILS_SERVER)
            .skip(1)
            .filter_map(|part| part.split_once(hydo_build::oci_warn::RAILS_SERVER_END))
            .map(|(p, _)| p)
            .filter(|p| p.starts_with('/') && !p.contains(char::is_whitespace))
            .collect();
        if !rails.is_empty() {
            if let Some(t) = add_tmpfs(
                &out,
                svc,
                &rails,
                "hydo onboard --auto: the Rails server makes it at its start",
            ) {
                out = t;
                for p in &rails {
                    said.push(format!("{svc}: a tmpfs at {p}, which the Rails server makes at its start (hydo/hydo.yaml)"));
                }
            }
        }
        if paths.is_empty() {
            continue;
        }
        // Milestone 445 (tentative number): a folder that holds the program's own tree gets
        // `writable: overlay` for the whole service, not a tmpfs that copies the program into RAM
        if why.contains("holds the image's working directory") {
            let Some(t) = add_overlay(
                &out,
                svc,
                "hydo onboard --auto: its image's build gives the folder of the program's own tree to the service's user; the changes live on the data disk, as in Docker's container layer",
            ) else {
                continue;
            };
            out = t;
            let tree = why
                .split(" holds the image's working directory")
                .next()
                .and_then(|x| x.rsplit(' ').next())
                .unwrap_or("a folder");
            said.push(format!("{svc}: writable: overlay, because {tree} holds the program's own tree, which its user writes (hydo/hydo.yaml)"));
            continue;
        }
        let Some(t) = add_tmpfs(
            &out,
            svc,
            &paths,
            "hydo onboard --auto: the image's build gives it to the service's user, who writes there",
        ) else {
            continue;
        };
        out = t;
        for p in paths {
            said.push(format!("{svc}: a tmpfs at {p}, which the image's build gives to the user that the service runs as (hydo/hydo.yaml)"));
        }
    }
    (!said.is_empty()).then_some((out, said))
}

/// Milestone 496 (tentative number): the services that `hydo build --check` says start as root
/// and switch to another user in their entrypoint (`services: <svc>: starts as root, and its
/// entrypoint ... switches to the user <user> (<uid>:<gid>) ...`): each of the service's mounts
/// of a folder on the data disk without `owner:` gets `owner: "<uid>:<gid>"`, so that the folder
/// belongs to that user while it is empty. Returns the new text and one line per service; None
/// when there is nothing to add.
pub fn owner_from_switch(text: &str, check: &str) -> Option<(String, Vec<String>)> {
    let mut out = text.to_string();
    let mut said = Vec::new();
    for l in check.lines() {
        if !l.contains(hydo_build::userswitch::MARK) {
            continue;
        }
        let Some(rest) = l.split("services: ").nth(1) else {
            continue;
        };
        let Some((svc, why)) = rest.split_once(": ") else {
            continue;
        };
        let Some(user) = why
            .split(hydo_build::userswitch::MARK)
            .nth(1)
            .and_then(|x| x.split_whitespace().next())
        else {
            continue;
        };
        let Some(nums) = why
            .split("`owner: \"")
            .nth(1)
            .and_then(|x| x.split('"').next())
            .filter(|n| {
                n.split(':').count() == 2
                    && n.split(':')
                        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            })
        else {
            continue;
        };
        let head = format!("\n  - name: {svc}\n");
        let Some(start) = out.find(&head).map(|i| i + head.len()) else {
            continue;
        };
        let end = out[start..]
            .find("\n  - ")
            .map(|i| start + i + 1)
            .unwrap_or(out.len());
        let mut block = String::new();
        let mut n = 0;
        for line in out[start..end].split_inclusive('\n') {
            let t = line.trim_start();
            let flow = t.starts_with("- {") && t.contains("src: /data/vol/");
            match line.find('}') {
                Some(k) if flow && !t.contains("owner:") && !t.contains("tmpfs: true") => {
                    block.push_str(&line[..k]);
                    block.push_str(&format!(", owner: \"{nums}\""));
                    let tail = &line[k..];
                    let (close, nl) = match tail.strip_suffix('\n') {
                        Some(x) => (x, "\n"),
                        None => (tail, ""),
                    };
                    block.push_str(close);
                    if !close.contains('#') {
                        block.push_str(&format!(
                            "   # hydo onboard --auto: its entrypoint switches to the user {user}"
                        ));
                    }
                    block.push_str(nl);
                    n += 1;
                }
                _ => block.push_str(line),
            }
        }
        if n == 0 {
            continue;
        }
        out = format!("{}{block}{}", &out[..start], &out[end..]);
        said.push(format!(
            "{svc}: its entrypoint switches from root to the user {user}, so {} on the data disk {} to {nums} while empty (owner: in hydo/hydo.yaml)",
            if n == 1 { "its folder".to_string() } else { format!("its {n} folders") },
            if n == 1 { "belongs" } else { "belong" }
        ));
    }
    (!said.is_empty()).then_some((out, said))
}

/// Milestone 558 (tentative number): the services that `hydo build --check` says start their
/// daemons through systemctl (`services: <svc>: its entrypoint script ... starts its daemons
/// through systemctl ...`, [`hydo_build::pidns::MARK`]) get `pid_namespace: true`, unless they
/// have the key. Returns the new text and one line per service; None when there is nothing to
/// add.
pub fn pid_namespace_from_check(text: &str, check: &str) -> Option<(String, Vec<String>)> {
    let mut out = text.to_string();
    let mut said = Vec::new();
    for l in check.lines() {
        if !l.contains(hydo_build::pidns::MARK) {
            continue;
        }
        let Some((svc, why)) = l
            .split("services: ")
            .nth(1)
            .and_then(|r| r.split_once(": "))
        else {
            continue;
        };
        let what = why
            .split(hydo_build::pidns::MARK)
            .nth(1)
            .and_then(|x| x.split('`').nth(1))
            .unwrap_or("service ... start");
        let Some(t) = add_pid_namespace(
            &out,
            svc,
            &format!("hydo onboard --auto: its start runs `{what}`, which hands over to systemctl, and systemctl starts nothing unless the program is process 1 of its own PID namespace (hydo build --check)"),
        ) else {
            continue;
        };
        out = t;
        said.push(format!(
            "{svc}: its start runs `{what}`, which hands over to systemctl: pid_namespace: true in hydo/hydo.yaml, so that it starts as process 1 of its own PID namespace, as under Docker"
        ));
    }
    (!said.is_empty()).then_some((out, said))
}

/// Milestone 558 (tentative number): `pid_namespace: true` for the service `svc` of a manifest's
/// text, with the comment `why`; None when the service is not there or has the key.
pub fn add_pid_namespace(text: &str, svc: &str, why: &str) -> Option<String> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len();
    let end = text[start..]
        .find("\n  - ")
        .map(|i| start + i + 1)
        .unwrap_or(text.len());
    if text[start..end]
        .lines()
        .any(|x| x.trim_start().starts_with("pid_namespace:"))
    {
        return None;
    }
    Some(format!(
        "{}    pid_namespace: true   # {why}\n{}",
        &text[..start],
        &text[start..]
    ))
}

/// Milestone 445 (tentative number): `writable: overlay` for the service `svc` of a manifest's
/// text, with the comment `why`, in place of its tmpfs on the user's home (`dst: "~"`), which
/// would hide the overlay's changes there. None when the service is not there or is writable
/// already.
pub fn add_overlay(text: &str, svc: &str, why: &str) -> Option<String> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len();
    let end = text[start..]
        .find("\n  - ")
        .map(|i| start + i + 1)
        .unwrap_or(text.len());
    let body = &text[start..end];
    if body
        .lines()
        .any(|l| l.trim_start().starts_with("writable:"))
    {
        return None;
    }
    let kept: String = body
        .split_inclusive('\n')
        .filter(|l| !(l.contains("tmpfs: true") && l.contains("dst: \"~\"")))
        .collect();
    Some(format!(
        "{}    writable: overlay   # {why}\n{kept}{}",
        &text[..start],
        &text[end..]
    ))
}

/// A tmpfs with the image's content at each of `paths` in the service `svc`'s `mounts:` of a
/// manifest's text, each with the comment `why`; None when the service is not there.
pub fn add_tmpfs(text: &str, svc: &str, paths: &[&str], why: &str) -> Option<String> {
    let mut out = text.to_string();
    {
        let head = format!("\n  - name: {svc}\n");
        let start = out.find(&head)?;
        let body = start + head.len();
        let end = out[body..]
            .find("\n  - ")
            .or_else(|| {
                out[body..]
                    .match_indices('\n')
                    .find(|(i, _)| {
                        let n = &out[body + i + 1..];
                        !n.is_empty() && !n.starts_with(' ') && !n.starts_with('\n')
                    })
                    .map(|(i, _)| i)
            })
            .map(|i| body + i)
            .unwrap_or(out.len());
        let lines: String = paths
            .iter()
            .map(|p| format!("      - {{tmpfs: true, dst: {p}, copy_up: true}}   # {why}\n"))
            .collect();
        match out[body..end].find("\n    mounts:\n") {
            Some(i) => {
                let at = body + i + "\n    mounts:\n".len();
                out.insert_str(at, &lines);
            }
            None => {
                let at = if end < out.len() { end + 1 } else { end };
                let mut add = format!("    mounts:\n{lines}");
                if at == out.len() && !out.ends_with('\n') {
                    add.insert(0, '\n');
                }
                out.insert_str(at, &add);
            }
        }
    }
    Some(out)
}

/// Milestone 451 (tentative number): the logs say that a program found no room
/// (`No space left on device`, ENOSPC).
pub fn no_space(logs: &str) -> bool {
    logs.lines()
        .any(|l| l.to_ascii_lowercase().contains("no space left on device"))
}

/// The services of `names` whose log in the run directory `out` (`logs/<service>.log`) says that
/// a program found no room ([`no_space`]).
fn no_space_services(out: &Path, names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|n| {
            std::fs::read(out.join("logs").join(format!("{n}.log")))
                .is_ok_and(|b| no_space(&String::from_utf8_lossy(&b)))
        })
        .cloned()
        .collect()
}

/// The data disk that [`add_overlay_on_full_root`] adds to an image service's writes: 2,048 MiB more (the
/// first start of Nextcloud's LinuxServer image copies about 700 MiB into its root).
pub const OVERLAY_DATA_MIB: u64 = 2048;

/// Milestone 451 (tentative number): on the Mac engine an image service's root lives in the
/// guest's RAM, and a first start that copies much into the image's own folders fills it (`No
/// space left on device`: Nextcloud's copy of about 700 MiB into `/app/www/public` in campaign
/// O). The service `svc` gets `writable: overlay` (its writes go to an overlay on the data disk,
/// as Docker's container layer, Milestone 434), and `data.size_mib` grows by
/// [`OVERLAY_DATA_MIB`]. Some((the new hydo.yaml, what changed)); None when the service is not
/// there, is not an image service, or has `writable:` already.
pub fn add_overlay_on_full_root(text: &str, svc: &str) -> Option<(String, String)> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)?;
    let body = start + head.len();
    let end = text[body..]
        .find("\n  - ")
        .map(|i| body + i)
        .unwrap_or(text.len());
    let keys: Vec<&str> = text[body..end]
        .lines()
        .take_while(|l| l.starts_with("    ") || l.is_empty())
        .filter(|l| !l.starts_with("     "))
        .map(str::trim_start)
        .collect();
    let image = keys
        .iter()
        .any(|l| l.starts_with("image:") || l.starts_with("image_ref:"));
    if !image || keys.iter().any(|l| l.starts_with("writable:")) {
        return None;
    }
    let mut out = format!(
        "{}    writable: overlay   # hydo onboard --auto: its first start found no room in its root, which the Mac engine keeps in guest RAM; its writes go to an overlay on the data disk\n{}",
        &text[..body],
        &text[body..]
    );
    let mut said = format!("{svc}: writable: overlay");
    if let Some(di) = out.find("\ndata:\n").map(|i| i + "\ndata:\n".len()) {
        if let Some(old) = out[di..]
            .strip_prefix("  size_mib: ")
            .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|n| n.parse::<u64>().ok())
        {
            let le = di + out[di..].find('\n').unwrap_or(out.len() - di);
            let new = old + OVERLAY_DATA_MIB;
            out = format!(
                "{}  size_mib: {new}   # the data disk: every volume lives here (the fault target); {OVERLAY_DATA_MIB} MiB more than the import's {old} for the overlay of {svc}{}",
                &out[..di],
                &out[le..]
            );
            said.push_str(&format!(", data.size_mib {old} -> {new}"));
        }
    }
    Some((out, said))
}

/// Milestone 432 (tentative number): the folders that a run's logs say a program could not write
/// to because the root is read-only (Ruby's `Errno::EROFS`, Node's `EROFS`, Python's `[Errno 30]`,
/// and C's `: Read-only file system`), each with the mount line to add.
pub fn read_only_hints(logs: &str) -> Vec<String> {
    read_only_dirs(logs)
        .iter()
        .filter(|d| *d != "/")
        .map(|d| format!("a program wrote to {d} on its read-only root: add `- {{tmpfs: true, dst: {d}, copy_up: true}}` to that service's mounts: in hydo/hydo.yaml (or a storage directory for data that must last)"))
        .collect()
}

/// How many of [`read_only_hints`] a failed first run prints before it counts the rest.
const HINTS_SHOWN: usize = 5;

/// Milestone 545 (tentative number): the first [`HINTS_SHOWN`] hints, and one line for the
/// rest. A start script that writes across the image's tree (Hi Events's `chown -R
/// /app/backend`) named 275 folders, one line each, before the line that said why the run
/// failed. So many folders need a container's writable root, not a tmpfs each.
pub fn bounded_hints(mut hints: Vec<String>) -> Vec<String> {
    if hints.len() > HINTS_SHOWN + 1 {
        let more = hints.len() - HINTS_SHOWN;
        hints.truncate(HINTS_SHOWN);
        hints.push(format!(
            "and {more} more folders on the read-only root: a program that writes across the image's files (such as `chown -R`) needs a container's writable root, `writable: overlay` on that service in hydo/hydo.yaml"
        ));
    }
    hints
}

/// The folders that a run's logs say a program could not write to because the root is
/// read-only.
pub fn read_only_dirs(logs: &str) -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    for l in logs.lines() {
        let low = l.to_ascii_lowercase();
        let Some(at) = low.find("read-only file system") else {
            continue;
        };
        let after = &l[at + "read-only file system".len()..];
        // the path after the message (Ruby: "@ rb_sysopen - /p", Node: ", open '/p'", Python:
        // ": '/p'"), or before it (C: "/p: Read-only file system")
        let cand = after
            .split([' ', '\'', '"', ','])
            .find(|w| w.starts_with('/'))
            .or_else(|| {
                l[..at]
                    .trim_end()
                    .trim_end_matches(':')
                    .rsplit([' ', '\'', '"', '('])
                    .next()
                    .filter(|w| w.starts_with('/'))
            })
            .or_else(|| {
                // Milestone 556 (tentative number): nginx quotes the path before the error's
                // number: `mkdir() "/var/lib/nginx/body" failed (30: Read-only file system)`
                l[..at]
                    .rsplit('"')
                    .skip(1)
                    .step_by(2)
                    .find(|w| w.starts_with('/') && !w.contains(' '))
            });
        let Some(p) = cand else { continue };
        let p = p.trim_end_matches([')', '.', ':', ';']);
        // a file's folder: a last part with a dot or a long name is a file the program made
        let d = match p.rsplit_once('/') {
            Some((d, last))
                if !d.is_empty()
                    && (last.contains('.') || last.len() > 24 || last.contains('_')) =>
            {
                d
            }
            // Milestone 479 (tentative number): a file at the root (Metabase's `/metabase.db`)
            // is in the folder `/`, which only a writable root covers
            Some(("", last)) if last.contains('.') => "/",
            _ => p,
        };
        if (d.len() > 1 || p.len() > 1) && !dirs.iter().any(|x| x == d) {
            dirs.push(d.to_string());
        }
    }
    dirs
}

/// Milestone 479 (tentative number): the folders that each service's own log
/// (`logs/<service>.log` of the run folder `out`) says it could not write on its read-only
/// root; the folders of all of the run's logs go to the service that the verdict names when no
/// service's log names one.
pub fn read_only_by_service(
    out: &Path,
    manifest: &str,
    logs: &str,
    verdict_svc: Option<&str>,
) -> Vec<(String, Vec<String>)> {
    let names: Vec<String> = services(manifest)
        .map(|v| v.into_iter().map(|s| s.name).collect())
        .unwrap_or_default();
    let mut v: Vec<(String, Vec<String>)> = names
        .iter()
        .filter_map(|n| {
            let b = std::fs::read(out.join("logs").join(format!("{n}.log"))).ok()?;
            let d = read_only_dirs(&String::from_utf8_lossy(&b));
            (!d.is_empty()).then(|| (n.clone(), d))
        })
        .collect();
    if v.is_empty() {
        if let Some(s) = verdict_svc {
            let d = read_only_dirs(logs);
            if !d.is_empty() {
                v.push((s.to_string(), d));
            }
        }
    }
    v
}

/// Milestone 479 (tentative number): the first line of a run's logs that says that a program
/// ran out of memory: Java's `OutOfMemoryError`, Node's `heap out of memory`, Python's
/// `MemoryError`, `Cannot allocate memory`, or the kernel's OOM killer.
pub fn out_of_memory(logs: &str) -> Option<String> {
    const SAID: &[&str] = &[
        "outofmemoryerror",
        "heap out of memory",
        "memoryerror",
        "cannot allocate memory",
        "out of memory: kill",
        "oom-kill",
    ];
    logs.lines()
        .find(|l| {
            let low = l.to_ascii_lowercase();
            SAID.iter().any(|w| low.contains(w))
        })
        .map(|l| l.trim().chars().take(120).collect())
}

/// Milestone 479 (tentative number): whether a failed run's diagnosis says that a service
/// exited before its readiness check passed (`service-exited`), or the run has no diagnosis and
/// its verdict is a service's start.
fn exited_at_start(out: &Path) -> bool {
    let Some(r) = json_at(&out.join("result.json")) else {
        return false;
    };
    match r["diagnosis"]["failure"].as_str() {
        Some(f) => f == "service-exited",
        None => r["verdict"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("ERROR service start (")),
    }
}

/// Whether the service `svc` of a manifest's text runs an image (`image:` or `image_ref:`).
fn image_service(text: &str, svc: &str) -> bool {
    let head = format!("\n  - name: {svc}\n");
    let Some(at) = text.find(&head) else {
        return false;
    };
    let body = &text[at + head.len()..];
    let end = body.find("\n  - ").unwrap_or(body.len());
    body[..end].lines().any(|l| {
        let t = l.trim_start();
        l.starts_with("    ")
            && !l.starts_with("     ")
            && (t.starts_with("image:") || t.starts_with("image_ref:"))
    })
}

/// Milestone 479 (tentative number): a secret that a service's log names where the service
/// refused to start: a line with the name of a secret variable of the service's environment
/// ([`hydo_compose::interp::own_secret_name`]) and a word of refusal (`invalid`, `must`,
/// `required`, `at least`, `length`, `missing`). The variable gets the test secret in the form
/// that the line names ("at least 32 characters", "64 hex"), else 64 hexadecimal digits; a
/// variable that the service lacks is added. Some((the new manifest, what changed)); None when
/// no log names such a variable or the value would not change.
pub fn secret_from_logs(manifest: &str, out: &Path) -> Option<(String, String)> {
    use hydo_compose::interp::{form_in, own_secret_name, secret_of_form, SecretForm};
    const REFUSAL: &[&str] = &[
        "invalid",
        "must",
        "required",
        "at least",
        "length",
        "missing",
        "not set",
        "too short",
        "should be",
        "expected",
        "refus",
        "is not",
        "isnotin",
        "minlength",
        "empty",
        "failed",
        "constraint",
    ];
    for s in services(manifest).ok()? {
        let Ok(b) = std::fs::read(out.join("logs").join(format!("{}.log", s.name))) else {
            continue;
        };
        // Milestone 505 (tentative number): without the terminal's color codes, which split a
        // name from its words (Kutt's `\x1b[34mJWT_SECRET\x1b[0m: undefined`)
        let log = strip_ansi(&String::from_utf8_lossy(&b));
        // the end of the log, where a refused start says why; a warning refuses nothing
        // (Metabase warns that `MB_SESSION_SECRET_KEY` is not set, and starts)
        let lines: Vec<&str> = log.lines().collect();
        let from = lines.len().saturating_sub(60);
        for (i, line) in lines.iter().enumerate().skip(from) {
            let low = line.to_ascii_lowercase();
            // Milestone 505 (tentative number): or a list under a line of refusal (Kutt's
            // `Missing environment variables:`, then `JWT_SECRET: undefined`), up to three
            // lines above
            let listed = !REFUSAL.iter().any(|w| low.contains(w))
                && lines[i.saturating_sub(3).max(from)..i].iter().any(|l| {
                    let l = l.to_ascii_lowercase();
                    l.trim_end().ends_with(':')
                        && ["missing", "required", "not set", "undefined"]
                            .iter()
                            .any(|w| l.contains(w))
                        && !l.contains("warn")
                });
            if !(listed || REFUSAL.iter().any(|w| low.contains(w))) || low.contains("warn") {
                continue;
            }
            // the upper-case names in the line that name a secret of the application
            let names: Vec<String> = line
                .split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
                .filter(|w| w.len() > 3 && w.contains('_') && own_secret_name(w))
                .map(str::to_string)
                .collect();
            for k in names {
                let form = form_in(line).unwrap_or(SecretForm::Hex(64));
                let v = secret_of_form(&k, form);
                let why = format!(
                    "hydo onboard --auto: {} refused it at its start: {}",
                    s.name,
                    line.trim()
                        .chars()
                        .take(160)
                        .collect::<String>()
                        .replace('"', "'")
                );
                match s.env.iter().find(|(x, _)| *x == k) {
                    Some((_, old)) if *old == v => continue,
                    Some((_, old)) => {
                        let t = set_env(manifest, &s.name, &k, &v, &why)?;
                        let (t, also) = set_env_alike(t, &s.name, &k, old, Some(&v), &why);
                        return Some((t, format!("{} refused {k} at its start (its log: {}); the test secret of {} characters in hydo/hydo.yaml{also}", s.name, line.trim().chars().take(160).collect::<String>(), v.len())));
                    }
                    None => {
                        let (t, _) = add_env(manifest, &s.name, &[(k.as_str(), v.as_str())], &why)?;
                        return Some((t, format!("{} needs {k} at its start (its log: {}); the test secret of {} characters in hydo/hydo.yaml", s.name, line.trim().chars().take(160).collect::<String>(), v.len())));
                    }
                }
            }
        }
    }
    None
}

/// Milestone 505 (tentative number): PostgreSQL's image from version 18 keeps its data in
/// `/var/lib/postgresql/18/docker` and refuses to start when its older data folder
/// `/var/lib/postgresql/data` is a mount ("in 18+, these Docker images are configured to store
/// database data in a format ...", "(unused mount/volume)"). A Compose file written for an older
/// image mounts its volume there, and a `postgres:latest` that became 18 stops at its first start,
/// in Docker as in hydo (Kanboard 1.2.60's `docker-compose.postgres.yml`). The service gets
/// `PGDATA: /var/lib/postgresql/data`, the image's documented setting for that mount, so its data
/// stays in the Compose file's volume. Some((the new text, what changed)), or None.
pub fn pgdata_from_logs(manifest: &str, out: &Path) -> Option<(String, String)> {
    for s in services(manifest).ok()? {
        let Ok(b) = std::fs::read(out.join("logs").join(format!("{}.log", s.name))) else {
            continue;
        };
        let log = String::from_utf8_lossy(&b);
        if !(log.contains("in 18+")
            && log.contains("/var/lib/postgresql/data (unused mount/volume)"))
            || s.env.iter().any(|(k, _)| k == "PGDATA")
        {
            continue;
        }
        let why = "hydo onboard --auto: PostgreSQL 18 refused the Compose file's mount of /var/lib/postgresql/data as an unused volume; its data goes there";
        let (t, _) = add_env(
            manifest,
            &s.name,
            &[("PGDATA", "/var/lib/postgresql/data")],
            why,
        )?;
        return Some((
            t,
            format!(
                "{}'s PostgreSQL 18 refused the Compose file's volume at /var/lib/postgresql/data, a folder of the images before 18; PGDATA: /var/lib/postgresql/data in its env: in hydo/hydo.yaml",
                s.name
            ),
        ));
    }
    None
}

/// Milestone 505 (tentative number): the last three lines of the service `svc`'s log in a run's
/// folder that are more than a rule of `=` or `-`, without color codes, joined by ` | `, at most
/// 240 characters. None without such lines.
fn log_end(out: &Path, svc: &str) -> Option<String> {
    let b = std::fs::read(out.join("logs").join(format!("{svc}.log"))).ok()?;
    let t = strip_ansi(&String::from_utf8_lossy(&b));
    let mut v: Vec<&str> = t
        .lines()
        .map(str::trim)
        .filter(|l| l.chars().any(|c| c.is_alphanumeric()))
        .collect();
    v = v.split_off(v.len().saturating_sub(3));
    let j = v.join(" | ");
    (!j.is_empty()).then(|| j.chars().take(240).collect())
}

/// A text without the terminal's color and cursor codes (`ESC [ ... letter`).
pub fn strip_ansi(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' && it.peek() == Some(&'[') {
            it.next();
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Milestone 503 (tentative number): an empty value of a service's `env:` that its program
/// refuses at its start. Compose gives a pass-through `KEY=${KEY}` that nothing sets an empty
/// value, and so does an example `.env`'s `KEY=`. Joplin Server stops at `TRANSCRIBE_ENABLED`
/// (`Invalid boolean value: ""`), and Rallly at `SECRET_PASSWORD` (`Too small: expected string to
/// have >=32 characters`, on the lines after the one that names it). The log's lines around the
/// last line that names the key must say that it was refused. A key whose words name a secret
/// (`SECRET`, `KEY`, `TOKEN`, `PASSWORD`, `SALT`), or whose refusal names a length, gets a test
/// secret in the form that the lines name. Any other key is left out of `env:`, so the program
/// takes the image's value or its own default. Returns the new text and what changed.
pub fn empty_from_logs(manifest: &str, out: &Path) -> Option<(String, String)> {
    use hydo_compose::interp::{form_in, secret_of_form, SecretForm};
    const REFUSAL: &[&str] = &[
        "invalid",
        "must be",
        "must not",
        "required",
        "at least",
        "too small",
        "too short",
        "missing",
        "expected",
        "could not parse",
        "cannot parse",
        "can't parse",
        "unable to parse",
        "failed to parse",
        "not a valid",
        "empty",
        "error",
    ];
    const SECRET_WORDS: &[&str] = &["SECRET", "KEY", "TOKEN", "PASSWORD", "SALT", "PEPPER"];
    const LENGTH_WORDS: &[&str] = &[
        "at least",
        ">=",
        "too small",
        "too short",
        "characters",
        "min length",
        "minlength",
        "length",
    ];
    // the service's log keeps its last lines; the first start's output, where a program says
    // which value it refused (Rallly's zod error), may be only in the guest's output stream
    let stream = agent_output(out);
    for s in services(manifest).ok()? {
        let b = std::fs::read(out.join("logs").join(format!("{}.log", s.name))).unwrap_or_default();
        let log = String::from_utf8_lossy(&b);
        let lines: Vec<&str> = log.lines().collect();
        let tail = &lines[lines.len().saturating_sub(200)..];
        let all: Vec<&str> = stream.lines().collect();
        for (k, v) in &s.env {
            if !v.is_empty() || k.len() < 4 {
                continue;
            }
            let word = |l: &str| {
                l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|w| w == k)
            };
            let (tail, at) = match tail.iter().rposition(|l| word(l)) {
                Some(at) => (tail, at),
                None => match all.iter().rposition(|l| word(l)) {
                    Some(at) => (&all[..], at),
                    None => continue,
                },
            };
            let window = tail[at.saturating_sub(4)..(at + 5).min(tail.len())]
                .join("\n")
                .to_ascii_lowercase();
            if !REFUSAL.iter().any(|w| window.contains(w))
                || tail[at].to_ascii_lowercase().contains("warn")
            {
                continue;
            }
            let line: String = tail[at]
                .trim()
                .chars()
                .take(160)
                .collect::<String>()
                .replace('"', "'");
            let secret = k
                .split('_')
                .any(|w| SECRET_WORDS.contains(&w.to_ascii_uppercase().as_str()))
                || LENGTH_WORDS.iter().any(|w| window.contains(w));
            if secret {
                let form = form_in(&window).unwrap_or(SecretForm::Hex(64));
                let v = secret_of_form(k, form);
                let why = format!(
                    "hydo onboard --auto: {} refused its empty value at its start: {line}",
                    s.name
                );
                let t = set_env(manifest, &s.name, k, &v, &why)?;
                let (t, also) = set_env_alike(t, &s.name, k, "", Some(&v), &why);
                return Some((
                    t,
                    format!(
                        "{} refused the empty {k} at its start (its log: {line}); the test secret of {} characters in hydo/hydo.yaml{also}",
                        s.name,
                        v.len()
                    ),
                ));
            }
            let why = format!(
                "hydo onboard --auto: {} refused the empty value at its start ({line}); left out, so the program takes the image's value or its own default",
                s.name
            );
            let t = drop_env(manifest, &s.name, k, &why)?;
            let (t, also) = set_env_alike(t, &s.name, k, "", None, &why);
            return Some((
                t,
                format!(
                    "{} refused the empty {k} at its start (its log: {line}); {k} is left out of its env: in hydo/hydo.yaml, so the program takes its own default{also}",
                    s.name
                ),
            ));
        }
    }
    None
}

/// Milestone 503 (tentative number): the output of the guest's programs in a run's folder, as
/// the agent's records of `one.log` carry it (`HYDO-AG ... {"data":"..."}`), decoded.
fn agent_output(out: &Path) -> String {
    let Ok(b) = std::fs::read(out.join("one.log")) else {
        return String::new();
    };
    let mut t = String::new();
    for l in String::from_utf8_lossy(&b).lines() {
        let Some(at) = l.find('{').filter(|_| l.starts_with("HYDO-AG ")) else {
            continue;
        };
        if let Ok(v) = serde_json::from_str::<Value>(&l[at..]) {
            if let Some(d) = v.get("data").and_then(Value::as_str) {
                t.push_str(d);
                if !d.ends_with('\n') {
                    t.push('\n');
                }
            }
        }
    }
    t
}

/// Milestone 543 (tentative number): one value per variable: the change that a repair made to
/// the key `k` of the service `svc` (the value `v`, or left out with `None`) also in every other
/// service whose `env:` has `k` with the value `old`, as one Compose variable gives every
/// service that names it. Before, only the service whose log named the key got the value, and
/// its siblings kept the empty one. Returns the text and a clause that names those services.
pub fn set_env_alike(
    text: String,
    svc: &str,
    k: &str,
    old: &str,
    v: Option<&str>,
    why: &str,
) -> (String, String) {
    let Ok(all) = services(&text) else {
        return (text, String::new());
    };
    let mut t = text;
    let mut also = Vec::new();
    for s in all.iter().filter(|s| s.name != svc) {
        if !s.env.iter().any(|(x, y)| x == k && y == old) {
            continue;
        }
        let next = match v {
            Some(v) => set_env(&t, &s.name, k, v, why),
            None => drop_env(&t, &s.name, k, why),
        };
        if let Some(n) = next {
            t = n;
            also.push(s.name.clone());
        }
    }
    let clause = if also.is_empty() {
        String::new()
    } else {
        format!(
            ", and the same in {} (one value per variable)",
            also.join(", ")
        )
    };
    (t, clause)
}

/// Milestone 503 (tentative number): the key `k` of the `env:` of the service `svc` turned into
/// a comment that says why it is left out. None when the service or the key is not there.
pub fn drop_env(text: &str, svc: &str, k: &str, why: &str) -> Option<String> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len();
    let end = text[start..]
        .find("\n  - name: ")
        .map(|i| start + i)
        .unwrap_or(text.len());
    let key = format!("\n      {k}:");
    let at = start - 1 + text[start - 1..end].find(&key)? + 1;
    let le = at + text[at..].find('\n').unwrap_or(text.len() - at);
    Some(format!("{}      # {k}: {why}{}", &text[..at], &text[le..]))
}

/// The value of the key `k` in the `env:` of the service `svc` of a manifest's text, set to `v`
/// with the comment `why`. None when the service or the key is not there.
pub fn set_env(text: &str, svc: &str, k: &str, v: &str, why: &str) -> Option<String> {
    let head = format!("\n  - name: {svc}\n");
    let start = text.find(&head)? + head.len();
    let end = text[start..]
        .find("\n  - name: ")
        .map(|i| start + i)
        .unwrap_or(text.len());
    let key = format!("\n      {k}:");
    let at = start - 1 + text[start - 1..end].find(&key)? + 1;
    let le = at + text[at..].find('\n').unwrap_or(text.len() - at);
    Some(format!(
        "{}      {k}: \"{v}\"   # {why}{}",
        &text[..at],
        &text[le..]
    ))
}

/// Milestone 437 (tentative number): the folder to give a tmpfs for a folder that a program
/// could not write: the first part of its path that holds scratch files (`tmp`, `cache`,
/// `log`), since the program writes beside it too (Rails's `/app/tmp/pids` and
/// `/app/tmp/cache`), else the folder itself.
pub fn scratch_root(d: &str) -> String {
    const SCRATCH: &[&str] = &["tmp", "temp", "cache", "log", "logs", "pids", "run"];
    let parts: Vec<&str> = d.split('/').collect();
    match parts
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, p)| SCRATCH.contains(p))
    {
        Some((i, _)) if i > 1 => parts[..=i].join("/"),
        _ => d.to_string(),
    }
}

/// Milestone 437 (tentative number): the service that a failed run's verdict names
/// (`ERROR service start (rails)`, `... (web) ...`), among the manifest's services.
pub fn verdict_service(verdict: &str, text: &str) -> Option<String> {
    let names: Vec<String> = services(text).ok()?.into_iter().map(|s| s.name).collect();
    verdict
        .split(['(', ')', ' ', ','])
        .find(|w| names.iter().any(|n| n == w))
        .map(str::to_string)
}

/// The schedule of `hydo onboard --auto`'s run without faults.
const CLEAN_RUN: &str = "disk=none | run";

/// The options of `hydo onboard --auto`'s first exploration, after `explore` (hydo guide
/// workflow, "The first hour of exploring").
fn explore_args(hydo: &Path, seeds: &str, workers: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--seeds",
        seeds,
        "--strategy",
        "process",
        "--no-shrink",
        "--out",
        "hydo-out/auto/explore",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    let groups = std::fs::read_to_string(hydo.join("hydo.yaml"))
        .map(|t| t.lines().any(|l| l.starts_with("groups:")))
        .unwrap_or(false);
    if groups {
        args.insert(4, "--cluster-faults".into());
    }
    if let Some(w) = workers {
        args.extend(["--workers".to_string(), w.to_string()]);
    }
    // Milestone 429: the losses that the systems document are known findings, not failures
    if hydo.join("known-findings.yaml").is_file() {
        args.extend([
            "--known-findings".to_string(),
            "hydo/known-findings.yaml".to_string(),
        ]);
    }
    args
}

/// Milestone 456 (tentative number): the options of step 4's `hydo explore --first-run` that let
/// the worker decide Milestone 452's fit of guest RAM after the run without faults
/// ([`fit_services_ram`] on `hydo/hydo.yaml`, the first measure at the first try), before the
/// exploration's first schedule. `--auto` decides the fit after a passing run at its first two
/// tries, and only for a hydo/ folder that it wrote.
fn first_fit_args(had_hydo: bool, tries: u32) -> Vec<String> {
    match (had_hydo, tries) {
        (false, 1) => vec!["--first-fit".into(), "hydo/hydo.yaml".into()],
        (false, 2) => vec!["--first-fit-again".into(), "hydo/hydo.yaml".into()],
        _ => Vec::new(),
    }
}

/// `hydo onboard --auto` after the import: generate, fetch, build, one clean run, explore.
pub fn run_auto(
    dir: &Path,
    had_hydo: bool,
    seeds: &str,
    workers: Option<&str>,
    explore: bool,
    fetch_tool: Option<&Path>,
) -> i32 {
    let t0 = std::time::Instant::now();
    let t0w = Some(std::time::SystemTime::now());
    let hydo = dir.join("hydo");
    let of = if explore { 5 } else { 4 };
    // 1. the client
    if had_hydo {
        println!("hydo: auto: step 1 of {of}, the client: hydo/workload/helper_drive.conf is there, kept as it is");
        // Milestone 540 (tentative number): a folder without a resource runs as it is, without
        // hydo-drive's commands, as the first --auto left it; before, --auto stopped here
        if !folder_has_resource(&hydo) {
            match strip_drive(&hydo) {
                Ok(_) => println!("hydo: auto:   the plan has no resource: the run goes on without hydo-drive's workload"),
                Err(e) => {
                    println!("hydo: auto: {e}");
                    return 1;
                }
            }
        }
        let plan =
            std::fs::read_to_string(hydo.join("workload/helper_drive.conf")).unwrap_or_default();
        let yaml = std::fs::read_to_string(hydo.join("hydo.yaml")).unwrap_or_default();
        let mut have = Vec::new();
        for d in ["workload", "checks"] {
            for e in std::fs::read_dir(hydo.join(d))
                .into_iter()
                .flatten()
                .flatten()
            {
                let rel = format!("{d}/{}", e.file_name().to_string_lossy());
                have.push((rel, std::fs::read_to_string(e.path()).unwrap_or_default()));
            }
        }
        let new = complete_drive(&plan, &yaml, &have);
        for (rel, text) in &new {
            let p = hydo.join(rel);
            if let Err(e) = std::fs::write(&p, text) {
                println!("hydo: auto: {}: {e}", p.display());
                return 1;
            }
            #[cfg(unix)]
            if rel != "hydo.yaml" {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
            }
        }
        if !new.is_empty() {
            let names: Vec<&str> = new.iter().map(|(r, _)| r.as_str()).collect();
            println!(
                "hydo: auto:   the plan's resources had no command that drives them: wrote hydo/{}",
                names.join(", hydo/")
            );
        }
    } else {
        println!("hydo: auto: step 1 of {of}, the client: hydo-drive's plan from the import, the images and the repository's API");
        let text = match std::fs::read_to_string(hydo.join("hydo.yaml")) {
            Ok(t) => t,
            Err(e) => {
                println!("hydo: auto: hydo/hydo.yaml: {e}");
                return 1;
            }
        };
        let g = match generate(&text, dir) {
            Ok(g) => g,
            Err(e) => {
                println!("hydo: auto: {e}");
                return 1;
            }
        };
        for l in &g.said {
            println!("hydo: auto:   {l}");
        }
        if let Err(e) = write(&g, &hydo) {
            println!("hydo: auto: {e}");
            return 1;
        }
        println!("hydo: auto:   wrote hydo/workload/helper_drive.conf, {} commands and checks, and hydo/hydo.yaml's workload, test:, checks: and errors:", g.files.len());
        // Milestone 540 (tentative number): no service has an API that hydo-drive writes to by
        // itself (Wallos): the first run goes on without a workload, and checks that the
        // services start and stay ready. Before, --auto stopped here, and a person had to write
        // a resource before any run
        if g.needs.is_some() {
            if let Err(e) = strip_drive(&hydo) {
                println!("hydo: auto: {e}");
                return 1;
            }
            println!("hydo: auto:   no service has an API that hydo-drive can write to by itself (no Redis-compatible store, no SQL database, no NATS, S3 or Kafka, no known web app, no OpenAPI description, no write route that the scan reads, and no write that the README or the docs show as a curl command or an HTTP request): the run goes on without a workload");
        }
    }
    // 2. the images
    let fetch = hydo.join("fetch-images.sh");
    if fetch.is_file() {
        let env: Vec<(&str, &std::ffi::OsStr)> = fetch_tool
            .map(|t| ("HYDO_FETCH_IMAGE", t.as_os_str()))
            .into_iter()
            .collect();
        let (ok, _) = step_env(
            2,
            of,
            "the images",
            dir,
            "sh",
            &[fetch.display().to_string()],
            &env,
        );
        // Milestone 499 (tentative number): the import built each `build:` image and pinned it,
        // and then `hydo onboard` wrote hydo/, `.gitignore` and `AGENTS.md`, which are inside a
        // build context of the repository's top (Healthchecks' `..`, Rallly's `.`). The script
        // builds the image again, gets other bytes, and stops at the pin. For a folder that
        // this run imported, the new build is the same sources with hydo's files: it is taken
        // and pinned again, once
        let local_build = std::fs::read_to_string(hydo.join("hydo-compose.lock.json"))
            .map(|t| t.contains("\"local_build\": true"))
            .unwrap_or(false);
        let ok = ok
            || {
                !had_hydo
                    && local_build
                    && {
                        println!("hydo: auto: an image built locally differs from the import's pin, most often because hydo onboard wrote hydo/, .gitignore and AGENTS.md into its build context after the import built it; the new build is taken and pinned again (HYDO_ACCEPT_REBUILD=1)");
                        step_env(
                            2,
                            of,
                            "the images, a local build pinned again",
                            dir,
                            "sh",
                            &[fetch.display().to_string()],
                            &[("HYDO_ACCEPT_REBUILD", std::ffi::OsStr::new("1"))],
                        )
                        .0
                    }
            };
        if !ok {
            println!("hydo: auto: fetching the images stopped (above): a person must make them reachable (a registry login, or `hydo compose --from-docker`), then run `hydo onboard --auto` again");
            return 1;
        }
    }
    // 3. the image, on a disk that the engine maps
    if !had_hydo {
        let check = || build_check(dir);
        if let Some(mut said) = check() {
            let y = hydo.join("hydo.yaml");
            if let (Ok(text), Some(r)) = (
                std::fs::read_to_string(&y),
                said.lines().find(|l| l.contains(" engine maps")),
            ) {
                if let Some((t, what)) = fit_disk(&text, r) {
                    if std::fs::write(&y, t).is_ok() {
                        println!("hydo: auto: {what}");
                        // Milestone 437 (tentative number): the check refuses a disk before it
                        // gives its warnings, so the warnings come from a second check (Twenty's
                        // `/app/.local-storage` got no tmpfs in campaign K)
                        if let Some(again) = check() {
                            said = again;
                        }
                    }
                } else {
                    // Milestone 445 (tentative number): no smaller data disk or root is enough;
                    // the build's refusal (step 3) names `drop:` and the largest folders, and
                    // these are the services that the test may leave out
                    let plan = std::fs::read_to_string(hydo.join("workload/helper_drive.conf"))
                        .unwrap_or_default();
                    println!("hydo: auto: the disk would be larger than hvx maps even with the smallest data disk and root; the build below says which image is too large and its largest folders for `drop:`");
                    if let Some(a) = disk_advice(&text, &plan, r) {
                        println!("hydo: auto: {a}");
                    }
                }
            }
            if let Some((t, what)) = std::fs::read_to_string(&y)
                .ok()
                .and_then(|text| fit_ram(&text, &said))
            {
                if std::fs::write(&y, t).is_ok() {
                    println!("hydo: auto: {what}");
                }
            }
            if let Some((t, lines)) = std::fs::read_to_string(&y)
                .ok()
                .and_then(|text| add_owned_mounts(&text, &said))
            {
                if std::fs::write(&y, t).is_ok() {
                    for l in lines {
                        println!("hydo: auto: {l}");
                    }
                }
            }
            // Milestone 489 (tentative number): a program that gathers entropy from the clock
            // stops at its start unless each read of the clock moves it by a seeded amount; the
            // manifest is new, so its first run gets the key
            if let Some((t, what)) = std::fs::read_to_string(&y)
                .ok()
                .and_then(|text| clock_jitter_from_check(&text, &said))
            {
                if std::fs::write(&y, t).is_ok() {
                    println!("hydo: auto: {what}");
                }
            }
            // Milestone 496 (tentative number): a service whose entrypoint switches from root to
            // another user gets its empty data folders given to that user
            if let Some((t, lines)) = std::fs::read_to_string(&y)
                .ok()
                .and_then(|text| owner_from_switch(&text, &said))
            {
                if std::fs::write(&y, t).is_ok() {
                    for l in lines {
                        println!("hydo: auto: {l}");
                    }
                }
            }
            // Milestone 558 (tentative number): a service whose start hands over to systemctl
            // starts as process 1 of its own PID namespace
            if let Some((t, lines)) = std::fs::read_to_string(&y)
                .ok()
                .and_then(|text| pid_namespace_from_check(&text, &said))
            {
                if std::fs::write(&y, t).is_ok() {
                    for l in lines {
                        println!("hydo: auto: {l}");
                    }
                }
            }
        }
    }
    // 5. the first exploration's command (hydo guide workflow, "The first hour of exploring")
    let exp = dir.join("hydo-out/auto/explore");
    let explore_args = explore.then(|| explore_args(&hydo, seeds, workers));
    // Milestone 437 (tentative number): a run whose service could not write to its read-only
    // root gets a tmpfs there and runs once more, as a person does with the diagnosis
    let mut tries = 0;
    // Milestone 479 (tentative number): each fix of a failed run without faults is made once
    // (a secret, an overlay) or while it finds something new (the folders of a read-only root)
    let mut secret_fixed = false;
    // Milestone 503 (tentative number): empty values that a program refuses, one per run
    let mut empties_fixed = 0;
    let mut pgdata_fixed = false;
    let mut overlay_fixed = false;
    let mut tmpfs_rounds = 0;
    let mut oom_raises = 0;
    let mut disk_refits = 0;
    let mut cpu_raised = false;
    let mut left_out = false;
    let mut switched = false;
    let (text, run_s, explored) = loop {
        tries += 1;
        let (ok, _) = step(
            3,
            of,
            "the image",
            dir,
            "hydo",
            &["build".into(), "hydo/hydo.yaml".into()],
        );
        // Milestone 499 (tentative number): a fix of the run below that adds a writable layer
        // (`writable: overlay`) or a tmpfs makes the disk larger, and the disk that fitted
        // before the first build may not fit any more (Linkwarden's 4,161 MiB). The data disk is
        // fitted again, as before the first build, at most twice
        if !ok && !had_hydo && disk_refits < 2 {
            let y = hydo.join("hydo.yaml");
            let refit = build_check(dir).and_then(|said| {
                let r = said.lines().find(|l| l.contains(" engine maps"))?;
                fit_disk(&std::fs::read_to_string(&y).ok()?, r)
            });
            if let Some((t, what)) = refit {
                if std::fs::write(&y, t).is_ok() {
                    disk_refits += 1;
                    println!("hydo: auto: the build stopped: {what}; the image once more");
                    continue;
                }
            }
        }
        if !ok {
            println!("hydo: auto: the build stopped (above): a person must fix what it names in hydo/hydo.yaml, then run `hydo onboard --auto` again");
            return 1;
        }
        // 4. one run without faults. Milestone 453 (tentative number): with an exploration, the
        // exploration's first worker runs it (`hydo explore --first-run`), so the guest boots
        // and provisions once for both; the exploration goes on when it passes. A worker that
        // did not boot ran nothing, and `hydo run` then gives the boot's diagnosis as before.
        let clean = dir.join("hydo-out/auto/clean");
        let _ = std::fs::remove_dir_all(&clean);
        let mut explored = false;
        let mut run_s = 0.0;
        if let Some(args) = &explore_args {
            let _ = std::fs::remove_dir_all(&exp);
            // Milestone 555 (tentative number): each phase of the runs gets at most
            // AUTO_RUN_LIMIT s of host time, so a run without faults that loops ends early
            let mut a: Vec<String> = vec![
                "explore".into(),
                "--first-run".into(),
                CLEAN_RUN.into(),
                "--first-out".into(),
                "hydo-out/auto/clean".into(),
                "--run-limit".into(),
                crate::busyrun::AUTO_RUN_LIMIT.to_string(),
            ];
            a.extend(first_fit_args(had_hydo, tries));
            a.extend(args.iter().cloned());
            let t = std::time::SystemTime::now();
            step(
                4,
                of,
                "one run without faults, on the first exploration's first worker (its guest boots once for both)",
                dir,
                "hydo",
                &a,
            );
            explored = exp.join("exploration.json").is_file();
            // the seconds from the command's start to the run's result
            run_s = std::fs::metadata(clean.join("result.json"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.duration_since(t).ok())
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
        }
        if !clean.join("result.json").is_file() {
            let (_, s) = step(
                4,
                of,
                "one run without faults",
                dir,
                "hydo",
                &[
                    "run".into(),
                    CLEAN_RUN.into(),
                    "--out".into(),
                    "hydo-out/auto/clean".into(),
                    // Milestone 555 (tentative number): a run without faults that loops ends
                    // after AUTO_RUN_LIMIT s of host time in one phase, not after an engine's
                    // exit budget (BullMQ's took 1,881 s on a KVM runner)
                    "--run-limit".into(),
                    crate::busyrun::AUTO_RUN_LIMIT.to_string(),
                ],
            );
            run_s = s;
        }
        let r = json_at(&clean.join("result.json"));
        let kind = r
            .as_ref()
            .and_then(|r| r["verdict"]["kind"].as_str())
            .unwrap_or("none")
            .to_string();
        let text = r
            .as_ref()
            .and_then(|r| r["verdict"]["text"].as_str())
            .unwrap_or("")
            .to_string();
        if kind == "ok" {
            // Milestone 452 (tentative number): services that needed more guest RAM than the
            // import guessed get it before the faults restart them (at most twice: a squeezed
            // guest's first measure is low). Milestone 456 (tentative number): the explorer's
            // worker decided the same fit after its run (`--first-fit`, [`first_fit_args`]) and
            // stopped before its first schedule, so no exploration ran at the import's guess
            let y = hydo.join("hydo.yaml");
            if !had_hydo && tries <= 2 && !explored {
                if let Some((t, what)) = std::fs::read_to_string(&y).ok().and_then(|m| {
                    json_at(&clean.join("resources.json"))
                        .and_then(|r| fit_services_ram(&m, &r, tries == 1))
                }) {
                    if std::fs::write(&y, t).is_ok() {
                        println!("hydo: auto: the run without faults passed ({text}), but {what}");
                        continue;
                    }
                }
            }
            // Milestone 487 (tentative number): a guest far above what it used goes down once,
            // before the first exploration (`hydo explore --first-fit` stopped before its first
            // schedule for the same reason)
            if !had_hydo && tries == 1 && !explored {
                if let Some((t, what)) = std::fs::read_to_string(&y)
                    .ok()
                    .and_then(|m| lower_ram_after(&m, &clean))
                {
                    if std::fs::write(&y, t).is_ok() {
                        println!("hydo: auto: the run without faults passed ({text}), but {what}");
                        continue;
                    }
                }
            }
            break (text, run_s, explored);
        }
        let logs = run_logs(&clean);
        let y = hydo.join("hydo.yaml");
        let manifest = std::fs::read_to_string(&y).unwrap_or_default();
        // Milestone 555 (tentative number): a busy guest (an exit budget used up, a SPIN, a
        // phase's host time) whose services repeat one line while nothing says that memory ran
        // short is a loop: the run's evidence decides before guest RAM is raised, and --auto
        // stops with the loop's line
        let ram_now = manifest
            .lines()
            .find_map(|l| l.strip_prefix("  ram_mib: "))
            .and_then(|v| v.split_whitespace().next())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(1024);
        let evidence = crate::busyrun::read(&clean);
        if let Some(lines) = crate::busyrun::loop_advice(&evidence, &text, &manifest, ram_now) {
            for l in lines {
                println!("hydo: auto: {l}");
            }
            return 1;
        }
        // Milestone 452 (tentative number): a SPIN with the import's guess of guest RAM is most
        // often a guest out of memory: the services' room doubles, once. Milestone 472
        // (tentative number): so is an exit budget used up
        if !had_hydo && tries <= 2 {
            if let Some((t, what)) = ram_after_starved(&manifest, &text) {
                if std::fs::write(&y, t).is_ok() {
                    println!("hydo: auto: the run without faults did not pass ({text}): {what}");
                    continue;
                }
            }
        }
        // Milestone 545 (tentative number): the services whose port never answered, though
        // their readiness checks passed (the invariant `services_answer`). Such a verdict names
        // the service, but no start failed, so the fixes of a failed start below do not apply
        let silent = silent_ports(&format!("{text}\n{logs}"));
        let svc = verdict_service(&text, &manifest).filter(|_| silent.is_empty());
        // Milestone 479 (tentative number): a program that ran out of memory at the import's
        // guess of guest RAM (Metabase's JVM takes a quarter of the RAM for its heap, where
        // Docker gives it a quarter of the host's): the services' room grows as after a SPIN,
        // at most twice
        if !had_hydo && oom_raises < 2 {
            if let Some(line) = out_of_memory(&logs) {
                if let Some((t, what)) =
                    grow_services_ram(&manifest, None, true, "had a program run out of memory")
                {
                    let t = t.replace(
                        ", as a guest out of memory does on the Mac and KVM engines",
                        "",
                    );
                    let what = what.replace(
                        ", which a guest out of memory gives on the Mac and KVM engines,",
                        "",
                    );
                    if std::fs::write(&y, t).is_ok() {
                        oom_raises += 1;
                        println!("hydo: auto: the run without faults did not pass ({text}): a program ran out of memory ({line}): {what}");
                        continue;
                    }
                }
            }
        }
        // Milestone 499 (tentative number): a program that died of SIGILL, which the diagnosis
        // explains as an instruction above the default `guest.cpu: v2` (Documenso's server, built
        // for x86-64-v3): `guest.cpu: v3`, once, as the diagnosis says
        if !had_hydo && !cpu_raised {
            let likely = r
                .as_ref()
                .and_then(|r| r["diagnosis"]["likely"].as_array())
                .map(|a| {
                    a.iter()
                        .any(|x| x.as_str().is_some_and(|t| t.contains("guest.cpu: v3")))
                })
                .unwrap_or(false);
            if likely {
                if let Some(t) = set_guest_key(
                    &manifest,
                    "cpu",
                    "v3",
                    "hydo onboard --auto: a program died of SIGILL at the default x86-64-v2 (no AVX or AVX2)",
                ) {
                    if std::fs::write(&y, t).is_ok() {
                        cpu_raised = true;
                        println!("hydo: auto: the run without faults did not pass ({text}): a program died of an illegal instruction, one that the default guest.cpu v2 lacks (AVX, AVX2); guest.cpu: v3 in hydo/hydo.yaml, and the image and the run once more");
                        continue;
                    }
                }
            }
        }
        // Milestone 479 (tentative number): a secret that a service's log names when it
        // refuses to start (a placeholder that the import did not know, a length that the
        // program asks): the test secret in the form that the log names, and the run once more
        if !had_hydo && !secret_fixed {
            if let Some((t, what)) = secret_from_logs(&manifest, &clean) {
                if std::fs::write(&y, t).is_ok() {
                    secret_fixed = true;
                    println!("hydo: auto: the run without faults did not pass ({text}): {what}; the image and the run once more");
                    continue;
                }
            }
        }
        // Milestone 505 (tentative number): PostgreSQL 18's image under a Compose file written
        // for an older one: its data folder where the file mounts its volume, once
        if !had_hydo && !pgdata_fixed {
            if let Some((t, what)) = pgdata_from_logs(&manifest, &clean) {
                if std::fs::write(&y, t).is_ok() {
                    pgdata_fixed = true;
                    println!("hydo: auto: the run without faults did not pass ({text}): {what}; the image and the run once more");
                    continue;
                }
            }
        }
        // Milestone 503 (tentative number): an empty value that a program refuses at its start
        // (a pass-through `KEY=${KEY}` that nothing sets): a test secret, or the program's own
        // default, and the run once more; up to four keys, one per run
        if !had_hydo && empties_fixed < 4 {
            if let Some((t, what)) = empty_from_logs(&manifest, &clean) {
                if std::fs::write(&y, t).is_ok() {
                    empties_fixed += 1;
                    println!("hydo: auto: the run without faults did not pass ({text}): {what}; the image and the run once more");
                    continue;
                }
            }
        }
        // Milestone 558 (tentative number): a service whose log says that systemctl ignored a
        // start (`Running in chroot, ignoring command 'start'`) starts as process 1 of its own
        // PID namespace, once per service
        if !had_hydo {
            let names: Vec<String> = services(&manifest)
                .map(|v| v.into_iter().map(|s| s.name).collect())
                .unwrap_or_default();
            let mut t = manifest.clone();
            let mut got: Vec<String> = Vec::new();
            for n in names {
                let log = std::fs::read(clean.join("logs").join(format!("{n}.log")))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                if !log.contains(crate::inspect::diagnose::IN_CHROOT) {
                    continue;
                }
                if let Some(t2) = add_pid_namespace(
                    &t,
                    &n,
                    "hydo onboard --auto: its log said `Running in chroot, ignoring command`: systemctl starts nothing unless the program is process 1 of its own PID namespace",
                ) {
                    t = t2;
                    got.push(n);
                }
            }
            if !got.is_empty() && std::fs::write(&y, &t).is_ok() {
                println!(
                    "hydo: auto: the run without faults did not pass ({text}): systemctl ignored a start of {} (`Running in chroot, ignoring command`); pid_namespace: true in hydo/hydo.yaml, and the image and the run once more",
                    got.join(", ")
                );
                continue;
            }
        }
        // Milestone 437 (tentative number), for the service that the verdict names; Milestone
        // 479 (tentative number): for each service whose own log names a folder, and again
        // while a run finds new folders (Metabase's start script writes four places); only when a
        // service's start failed (PhotoPrism's writes to `/etc/ssl/certs` stopped nothing)
        let mut fixed: Vec<String> = Vec::new();
        let mut t = manifest.clone();
        if !had_hydo && tmpfs_rounds < 3 && svc.is_some() {
            for (s, dirs) in read_only_by_service(&clean, &manifest, &logs, svc.as_deref()) {
                // a write to the system's files or to the root's top (`/etc/group`,
                // `/metabase.db`): the root of a container, `writable: overlay`, as no tmpfs of
                // one folder covers a start script that writes there
                let system = dirs
                    .iter()
                    .any(|d| d == "/" || d == "/etc" || d.starts_with("/etc/"));
                if system && image_service(&t, &s) {
                    if let Some(t2) = add_overlay(
                        &t,
                        &s,
                        "hydo onboard --auto: it wrote to the system's files on its read-only root in the run without faults; its writes go to a layer on the data disk, as a container's do",
                    ) {
                        t = t2;
                        overlay_fixed = true;
                        fixed.push(format!(
                            "{s} wrote to {} (a container's writable root for it, writable: overlay)",
                            dirs.join(", ")
                        ));
                        continue;
                    }
                }
                let mut roots: Vec<String> = Vec::new();
                for d in dirs.into_iter().filter(|d| d != "/") {
                    let r = scratch_root(&d);
                    if !roots.contains(&r) && !t.contains(&format!("dst: {r},")) {
                        roots.push(r);
                    }
                }
                if roots.is_empty() {
                    continue;
                }
                let paths: Vec<&str> = roots.iter().map(String::as_str).collect();
                if let Some(t2) = add_tmpfs(
                    &t,
                    &s,
                    &paths,
                    "hydo onboard --auto: the service wrote here on its read-only root in the run without faults",
                ) {
                    t = t2;
                    fixed.push(format!("{s} wrote to {}", roots.join(", ")));
                }
            }
        }
        if !fixed.is_empty() && std::fs::write(&y, &t).is_ok() {
            tmpfs_rounds += 1;
            println!(
                "hydo: auto: the run without faults did not pass ({text}): {} on its read-only root; a tmpfs there in hydo/hydo.yaml, and the image and the run once more",
                fixed.join("; ")
            );
            continue;
        }
        // Milestone 479 (tentative number): a service that exited at its start while its logs
        // name no cause that hydo knows: Docker gives a container a writable layer, and a
        // write to the read-only root is the most common cause that a log does not name (Docmost's
        // logger dropped the error of its write of `index.html`). The service gets the root of a
        // container (`writable: overlay`, its writes in a layer on the data disk), once
        if !had_hydo && !overlay_fixed && exited_at_start(&clean) {
            if let Some(s) = svc.as_deref().filter(|s| image_service(&manifest, s)) {
                if let Some(t) = add_overlay(
                    &manifest,
                    s,
                    "hydo onboard --auto: it exited at its start in the run without faults, and its logs named no cause; its writes go to a layer on the data disk, as a container's do",
                ) {
                    if std::fs::write(&y, t).is_ok() {
                        overlay_fixed = true;
                        println!(
                            "hydo: auto: the run without faults did not pass ({text}): {s} exited at its start, and its logs name no cause that hydo knows{}; a container's writable root for it (writable: overlay) in hydo/hydo.yaml, and the image and the run once more",
                            log_end(&clean, s)
                                .map(|e| format!(" (its log ends: {e})"))
                                .unwrap_or_default()
                        );
                        continue;
                    }
                }
            }
        }
        // Milestone 451 (tentative number): on the Mac engine a service's root in guest RAM that
        // its first start filled gets an overlay on the data disk, and the image and the run go
        // once more (a root on the disk, guest.root: disk, is read-only: no room is not the cause)
        let ram_root = cfg!(target_os = "macos")
            && !manifest
                .lines()
                .any(|l| l.trim_start().starts_with("root: disk"));
        // ... and an image whose kernel and compressed root do not fit in guest RAM at all gets
        // its root on the disk (the build's check foresees most such roots: fit_ram)
        if !had_hydo
            && ram_root
            && tries == 1
            && logs.contains(crate::inspect::diagnose::ROOT_TOO_BIG)
        {
            if let Some(t) = with_root_disk(
                &manifest,
                "the Mac engine could not load the root into guest RAM (hydo onboard --auto)",
            ) {
                if std::fs::write(&y, t).is_ok() {
                    println!(
                        "hydo: auto: the run without faults did not pass: the kernel and the compressed root do not fit in guest RAM; guest.root: disk in hydo/hydo.yaml, and the image and the run once more"
                    );
                    continue;
                }
            }
        }
        if !had_hydo && ram_root && tries == 1 && no_space(&logs) {
            let names: Vec<String> = services(&manifest)
                .map(|v| v.into_iter().map(|s| s.name).collect())
                .unwrap_or_default();
            let mut full = no_space_services(&clean, &names);
            if full.is_empty() {
                full.extend(svc.clone());
            }
            let mut t = manifest.clone();
            let mut said = Vec::new();
            for s in &full {
                if let Some((t2, what)) = add_overlay_on_full_root(&t, s) {
                    t = t2;
                    said.push(what);
                }
            }
            if !said.is_empty() && std::fs::write(&y, t).is_ok() {
                println!(
                    "hydo: auto: the run without faults did not pass ({text}): a program found no room (No space left on device), and on the Mac engine an image service's root lives in guest RAM; {} in hydo/hydo.yaml, and the image and the run once more",
                    said.join("; ")
                );
                continue;
            }
        }
        let planned = plan_lines(&clean);
        // Milestone 540 (tentative number): a resource of this run's plan that the app refused
        // (a write route that answers 400 or 403, a sign-in that no login passes, an API key
        // that a person makes, an install step) stopped the whole first run, though the system
        // itself had started. Such a resource is left out of the plan, its lines kept as
        // comments with the app's answer, and the run goes once more with the other resources,
        // or without hydo-drive's workload when none is left, once
        // Milestone 552 (tentative number): a resource whose sign-in the app answered is off
        // (Dagu's "Authentication is not enabled" for its login route under basic
        // authentication) signs in the other way that the Compose file and the description
        // give, once, before anything is left out
        if !had_hydo && !switched && !left_out && text.contains("provision failed") {
            let pf = hydo.join("workload/helper_drive.conf");
            let mut plan = std::fs::read_to_string(&pf).unwrap_or_default();
            let mut said: Vec<String> = Vec::new();
            for (id, why) in refused_resources(&planned) {
                if let Some((p, what)) = switch_signin(&plan, &id, &why, &manifest, dir) {
                    plan = p;
                    said.push(format!("{id}: {what}"));
                }
            }
            if !said.is_empty() && std::fs::write(&pf, &plan).is_ok() {
                switched = true;
                println!(
                    "hydo: auto: the run without faults did not pass ({text}): {}; hydo/workload/helper_drive.conf changed, and the image and the run once more",
                    said.join("; ")
                );
                continue;
            }
        }
        if !had_hydo && !left_out && text.contains("provision failed") {
            let refused = refused_resources(&planned);
            let pf = hydo.join("workload/helper_drive.conf");
            let mut plan = std::fs::read_to_string(&pf).unwrap_or_default();
            let mut said: Vec<String> = Vec::new();
            for (id, why) in &refused {
                if let Some(p) = leave_out(&plan, id, why) {
                    plan = p;
                    said.push(format!("{id} ({why})"));
                }
            }
            if !said.is_empty() && std::fs::write(&pf, &plan).is_ok() {
                left_out = true;
                let rest = if plan_has_resource(&plan) {
                    "the run goes on with the plan's other resources".to_string()
                } else {
                    match strip_drive(&hydo) {
                        Ok(true) => "no resource is left, and the run goes on with the other workloads (hydo-sql)".to_string(),
                        Ok(false) => "no resource is left, and the run goes on without a workload".to_string(),
                        Err(e) => {
                            println!("hydo: auto: {e}");
                            return 1;
                        }
                    }
                };
                println!(
                    "hydo: auto: the run without faults did not pass ({text}): the app refused the plan's resource {}; it is left out of hydo/workload/helper_drive.conf, its lines kept as comments with the app's answer; {rest}; the image and the run once more",
                    said.join(", ")
                );
                continue;
            }
        }
        for l in planned {
            println!("hydo: auto: {l}");
        }
        if logs.contains(crate::inspect::diagnose::ROOT_TOO_BIG) {
            println!("hydo: auto: {}", crate::inspect::diagnose::ROOT_TOO_BIG_WHY);
        }
        for l in bounded_hints(read_only_hints(&logs)) {
            println!("hydo: auto: {l}");
        }
        // Milestone 545 (tentative number): each service whose port did not answer, by name
        for one in &silent {
            let name = one.split(' ').next().unwrap_or("");
            println!(
                "hydo: auto: {name} did not answer on its port {} after the run, though its readiness check passed: the service started, but what serves its port did not{}",
                one[name.len()..].trim(),
                log_end(&clean, name)
                    .map(|e| format!(" (its log ends: {e})"))
                    .unwrap_or_default()
            );
        }
        // Milestone 505 (tentative number): the end of the log of the service that the verdict
        // names, where a program says why it stopped
        if let Some(e) = svc.as_deref().and_then(|s| log_end(&clean, s)) {
            println!(
                "hydo: auto: {}'s log ends: {e}",
                svc.as_deref().unwrap_or("")
            );
        }
        println!(
            "hydo: auto: the run without faults did not pass ({}): a person must read `hydo report hydo-out/auto/clean` and fix the plan, the service or a check before an exploration means anything",
            if text.is_empty() { "no verdict".to_string() } else { text }
        );
        return 1;
    };
    // the run's result came before the exploration that went on after it (Milestone 453)
    let to_clean = match (explored, t0w) {
        (true, Some(w)) => std::fs::metadata(dir.join("hydo-out/auto/clean/result.json"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.duration_since(w).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or_else(|| t0.elapsed().as_secs_f64()),
        _ => t0.elapsed().as_secs_f64(),
    };
    println!("hydo: auto: the run without faults passed: {text} ({run_s:.0} s; {to_clean:.0} s from the start of --auto)");
    // Milestone 540 (tentative number): a pass without a workload says what it did not test.
    // Milestone 551 (tentative number): so does a pass whose workload wrote nothing through the
    // app's own API, and the line is the last one of `--auto`, also after an exploration
    let untested = untested(&hydo);
    if let Some(u) = &untested {
        println!("hydo: auto: the run passed with {u}");
    }
    if !explore {
        return 0;
    }
    // 5. the first exploration
    match (&explore_args, explored) {
        (Some(_), true) => println!(
            "hydo: auto: step 5 of {of}, the first exploration: it went on in step 4's command, on the workers that ran the run without faults"
        ),
        (Some(args), false) => {
            let _ = std::fs::remove_dir_all(&exp);
            let mut a = vec!["explore".to_string()];
            a.extend(args.iter().cloned());
            step(5, of, "the first exploration", dir, "hydo", &a);
        }
        (None, _) => {}
    }
    let e = json_at(&exp.join("exploration.json"));
    let n = e
        .as_ref()
        .and_then(|e| e["summary"]["schedules"].as_u64())
        .unwrap_or(0);
    let f = e
        .as_ref()
        .and_then(|e| e["summary"]["failures"].as_u64())
        .unwrap_or(0);
    let known = e
        .as_ref()
        .and_then(|e| e["failures"].as_array())
        .map(|a| a.iter().filter(|x| !x["known"].is_null()).count())
        .unwrap_or(0);
    let known_s = if known > 0 {
        format!(" ({known} of them a loss that the system documents for its settings, known by hydo/known-findings.yaml)")
    } else {
        String::new()
    };
    println!(
        "hydo: auto: {f} of {n} schedules failed{known_s}, {:.0} minutes from the start of --auto; `hydo report hydo-out/auto/explore` lists the problems, and each one's command replays it",
        t0.elapsed().as_secs_f64() / 60.0
    );
    if let Some(u) = &untested {
        println!("hydo: auto: the exploration's runs had {u}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 509 (tentative number): a SQL-only folder whose plan gained a resource gets the
    /// commands and the check that drive it; a folder with its own hydo-drive commands does not.
    #[test]
    fn a_kept_folder_gets_the_commands_of_its_plans_new_resource() {
        let plan = "settle 60\nresource r0 http 10.89.0.11:4242\n  service web\n  write POST /api/items {\"name\":\"{id}\"}\n  read /api/items/{id}\n  list /api/items\n";
        let sql = vec![(
            "workload/parallel_driver_sql_set_add".to_string(),
            "#!/bin/sh\nexec hydo-sql set add db\n".to_string(),
        )];
        let yaml = "name: x\nworkload:\n  steps: 20\nerrors: true\n";
        let out = complete_drive(plan, yaml, &sql);
        let names: Vec<&str> = out.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            names,
            [
                "workload/first_drive_init",
                "workload/parallel_driver_drive_write",
                "checks/eventually_drive_serves",
                "workload/parallel_driver_drive_list",
                "hydo.yaml"
            ]
        );
        let y = &out.last().unwrap().1;
        assert!(y.starts_with(yaml), "{y}");
        assert!(
            y.contains("checks:\n  - id: writes\n    type: messages\n    history: drive"),
            "{y}"
        );
        // a `checks:` key with items: the check goes first under it
        let y2 = "name: x\nchecks:   # mine\n  - id: own\n    type: sql\n";
        let out = complete_drive(plan, y2, &sql);
        let t = &out.iter().find(|(p, _)| p == "hydo.yaml").unwrap().1;
        assert!(t.contains("checks:   # mine\n  - id: writes\n"), "{t}");
        assert!(t.ends_with("  - id: own\n    type: sql\n"), "{t}");
        // the folder drives the plan already, or the plan has no resource
        let mut own = sql.clone();
        own.push((
            "workload/first_mine".into(),
            "#!/bin/sh\nhydo-drive init\n".into(),
        ));
        assert!(complete_drive(plan, yaml, &own).is_empty());
        assert!(complete_drive("settle 60\n# resource r0 http a:1\n", yaml, &sql).is_empty());
        // the check is there already: only the commands
        let y3 = "checks:\n  - id: writes\n    history: drive\n";
        assert!(complete_drive(plan, y3, &sql)
            .iter()
            .all(|(p, _)| p != "hydo.yaml"));
    }

    /// Milestone 449: the driver's stop note is in four files of a run, three of them JSON, and
    /// one cut at the server's first line break. `--auto` names it once, as one line of words.
    /// Milestone 489 (tentative number): `hydo build --check` named a program that gathers
    /// entropy from the clock, and the new manifest gets the key with its reason.
    #[test]
    fn a_program_that_gathers_entropy_from_the_clock_sets_the_key() {
        let check = "hydo-build: hydo/hydo.yaml OK (2 services, 0 invariants, 4 workload steps)\n\
                     hydo-build: warning: programs that gather entropy from the clock: services: signer: /rustlsrng carries AWS-LC's CPU jitter entropy source. Each read of the guest's clock ...\n";
        let y = "format: 1\nname: x\n\nguest:\n  ram_mib: 1024\n  cpu: v2\n\nservices:\n  - name: signer\n";
        let (t, said) = clock_jitter_from_check(y, check).unwrap();
        assert_eq!(
            t,
            "format: 1\nname: x\n\nguest:\n  clock_jitter: true   # services: signer: /rustlsrng carries AWS-LC's CPU jitter entropy source, which stops at its start when every read of the clock moves it by the same step (hydo build --check)\n  ram_mib: 1024\n  cpu: v2\n\nservices:\n  - name: signer\n"
        );
        assert!(
            said.starts_with("services: signer: /rustlsrng carries"),
            "{said}"
        );
        let v =
            hydo_manifest::yaml::parse_yaml(&t, "hydo.yaml").unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(v["guest"]["clock_jitter"], serde_json::json!(true));
        assert_eq!(v["guest"]["ram_mib"], serde_json::json!(1024));
        // the key is there already (true or false): a person's choice stays
        assert!(clock_jitter_from_check(&t, check).is_none());
        let off = y.replace("  cpu: v2\n", "  cpu: v2\n  clock_jitter: false\n");
        assert!(clock_jitter_from_check(&off, check).is_none());
        // no warning, nothing to do
        assert!(clock_jitter_from_check(y, "hydo-build: hydo/hydo.yaml OK\n").is_none());
        // a manifest without guest: gets the block before services:
        let bare = "format: 1\nname: x\nservices:\n  - name: signer\n";
        let t = set_clock_jitter(bare, "why").unwrap();
        assert_eq!(
            t,
            "format: 1\nname: x\nguest:\n  clock_jitter: true   # why\n\nservices:\n  - name: signer\n"
        );
    }

    #[test]
    fn a_plan_line_is_named_once_in_words() {
        let dir = std::env::temp_dir().join(format!("hydo-plan-lines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("commands")).unwrap();
        let line = "hydo-drive: plan: resource r1 (10.89.0.11:443): the write failed: PUT /s/r1-trial: \
                    400 <html>\r\n<head><title>400 The plain HTTP request was sent to HTTPS port</title></head>\r\n</html>; \
                    `write`, `sid` or `read` line of hydo/workload/helper_drive.conf needs a person";
        let words = line.replace("\r\n", " | ");
        // the console: the driver's output, cut by the answer's line breaks
        std::fs::write(
            dir.join("one.log"),
            format!("boot\n{}\nmore\n", line.replace("\r\n", "\n")),
        )
        .unwrap();
        // the transcript's note, with the breaks as the controller writes them
        let note = serde_json::json!({"by": "cmd:3", "line": words, "n": 38819, "t": "note"});
        std::fs::write(
            dir.join("control.jsonl"),
            format!("{{\"control\":1}}\n{note}\n"),
        )
        .unwrap();
        // the agent's answer to a read of the driver's output
        let read =
            serde_json::json!({"data": format!("{line}\n"), "eof": true, "op": "read", "v": 1});
        std::fs::write(dir.join("one.agent.log"), format!("{read}\n")).unwrap();
        // a whole JSON document with the string in it
        let doc = serde_json::json!({"outputs": [{"text": format!("{line}\n")}]});
        std::fs::write(
            dir.join("commands/result.json"),
            serde_json::to_string_pretty(&doc).unwrap(),
        )
        .unwrap();
        assert_eq!(plan_lines(&dir), vec![words]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const IMPORTED: &str = "format: 1\nname: df\ndescription: \"imported from docker-compose.yaml (3 services); TODO: what is tested\"\nnetwork: bridge\nguest:\n  ram_mib: 1024\nservices:\n  - name: df1\n    image_ref: \"ghcr.io/dragonflydb/dragonfly:v2.1.0\"\n    cmd: [dragonfly, \"--dir=/data\"]\n    addr: 10.89.0.11\n    ready: \"true\"\n    restart: \"always\"\n  - name: df2\n    image_ref: \"ghcr.io/dragonflydb/dragonfly:v2.1.0\"\n    cmd: [dragonfly, \"--replicaof=df1:6379\"]\n    addr: 10.89.0.12\n    ready: \"true\"\n  - name: db\n    image_ref: \"postgres:16\"\n    port: 5432\n    ready: \"pg_isready\"\nworkload:\n  steps: 20\n  run: |\n    echo TODO\n    exit 1\n  timeout: 300\ninvariants:\n  - id: todo\n    cmd: |\n      exit 2\nfaults: [kill, cut]\n";

    /// Milestone 427: the build's refusal of a disk larger than hvx maps shrinks the data disk,
    /// then the root partition down to 1.08 times its content.
    /// Milestone 443 (tentative number): on the Mac the root lives in guest RAM; the check's
    /// warning raises guest.ram_mib to what the root needs at boot, or to the import's value
    /// with the root on top, whichever is larger.
    #[test]
    fn a_root_larger_than_guest_ram_is_fitted() {
        let y = "format: 1\nname: kk\nnetwork: bridge\n\nguest:\n  ram_mib: 1024   # a guess: 768 MiB for the services and the kernel; raise it if a service runs out\n  clock_start: 1797465600\n\nservices:\n  - name: web\n";
        // the roots' warning (Karakeep's sizes in campaign M)
        let roots = "hydo-build: warning: the image services' roots need about 2600 MiB unpacked (web 2500 MiB, meilisearch 100 MiB), and the whole root about 2712 MiB of the guest's RAM with hydo's own files. On the Mac engine the root lives there: the kernel holds the compressed root, about 962 MiB, while it unpacks it into a file system that Linux gives half of the RAM it has then, about 0 MiB of guest.ram_mib: 1024. The guest stops at boot with `Initramfs unpacking failed`. To fix it: guest.ram_mib: 6656 or more gives the roots the room (now 1024)";
        let (t, said) = fit_ram(y, roots).unwrap();
        let want = hydo_build::oci::ram_for_initramfs(2712, 962);
        assert_eq!(want, 6656);
        assert!(
            t.contains(&format!(
                "\nguest:\n  ram_mib: {want}   # the import's 1024 MiB"
            )),
            "{t}"
        );
        assert!(t.contains("\n  clock_start: 1797465600\n"), "{t}");
        assert_eq!(t.matches("ram_mib:").count(), 1, "{t}");
        assert_eq!(
            said,
            format!("the root takes about 2712 MiB of the guest's RAM on the Mac engine: guest.ram_mib 1024 -> {want} in hydo/hydo.yaml")
        );
        // one root (the single-root warning): the import's value with the root on top is larger
        let one = hydo_build::oci::initramfs_warning(500, 120, 1024, "web").unwrap();
        let y2 = y.replace("ram_mib: 1024", "ram_mib: 1280");
        let w = format!("hydo-build: warning: {one}");
        let (t2, _) = fit_ram(&y2, &w).unwrap_or_else(|| panic!("{w}"));
        assert!(t2.contains("\n  ram_mib: 1792   # "), "{t2}");
        // Milestone 451 (tentative number): a root beyond the most RAM goes on the disk
        let (t3, said3) = fit_ram(y, &roots.replace("2712 MiB of", "9000 MiB of")).unwrap();
        assert!(
            t3.contains("\nguest:\n  root: disk   # the root on the image's disk: about 9000 MiB"),
            "{t3}"
        );
        assert!(t3.contains("\n  ram_mib: 1024   # a guess"), "{t3}");
        assert!(
            said3.ends_with("guest.root: disk in hydo/hydo.yaml"),
            "{said3}"
        );
        // ... once
        assert!(fit_ram(&t3, &roots.replace("2712 MiB of", "9000 MiB of")).is_none());
        assert_eq!(
            with_root_disk("name: a\nguest:\n  ram_mib: 512\nservices: []\n", "why"),
            Some("name: a\nguest:\n  root: disk   # the root on the image's disk: why\n  ram_mib: 512\nservices: []\n".into())
        );
        assert!(with_root_disk("name: a\nservices: []\n", "why").is_none());
        // nothing to do: no such warning, no ram_mib: under guest:
        assert!(fit_ram(y, "hydo-build: warning: something else").is_none());
        assert!(fit_ram(&y.replace("  ram_mib: 1024", "  cpu: v3"), roots).is_none());
    }

    /// Milestone 452 (tentative number): services that used more guest RAM in the run without
    /// faults than the import guessed get it: Twenty's server and worker beside 1,280 MiB.
    #[test]
    fn services_that_need_more_ram_get_it() {
        let res = |kib: &[u64]| -> Value {
            let s: Vec<Value> = kib
                .iter()
                .map(|k| serde_json::json!({"service": "x", "rss_kib": k}))
                .collect();
            serde_json::json!({"accounts": [
                {"at": "exit", "services": [{"service": "x", "rss_kib": 1}]},
                {"at": "end", "services": s}
            ]})
        };
        let y = "name: tw\nguest:\n  ram_mib: 1280   # a guess: 1024 MiB for the services\n  clock_start: 1\n\nservices: []\n";
        // x86_64: a squeezed guest (1,100 of 1,280 MiB): the room at least doubles
        let (t, said) = fit_services_ram(y, &res(&[945_372, 179_000]), true).unwrap();
        assert!(
            t.contains("\nguest:\n  ram_mib: 2560   # 2560 MiB for the services and the kernel (hydo onboard --auto: the services used about 1099 MiB"),
            "{t}"
        );
        assert!(t.contains("it was 1280)\n  clock_start: 1\n"), "{t}");
        assert!(said.contains("guest.ram_mib 1280 -> 2560"), "{said}");
        // the second measure (1,952 MiB at 2,560): half more and the kernel's 256
        let (t2, _) = fit_services_ram(&t, &res(&[945_372, 1_052_988]), false).unwrap();
        assert!(t2.contains("\n  ram_mib: 3328   # 3328 MiB for"), "{t2}");
        assert_eq!(t2.matches("ram_mib:").count(), 1, "{t2}");
        // ... and then it fits
        assert!(fit_services_ram(&t2, &res(&[945_372, 1_052_988]), false).is_none());
        // the Mac: the root takes its part of guest RAM; only the services' share grows
        let mac = "name: tw\nguest:\n  ram_mib: 5376   # the import's 1280 MiB for the services and the kernel, and the root: on the Mac engine it lives in guest RAM (about 2317 MiB unpacked)\n\nservices: []\n";
        let (m, _) = fit_services_ram(mac, &res(&[945_372, 1_052_988, 147_976]), true).unwrap();
        assert!(
            m.contains("\n  ram_mib: 7680   # 3584 MiB for the services and the kernel (hydo onboard --auto"),
            "{m}"
        );
        assert!(
            m.contains("it was 1280), and the root: on the Mac engine"),
            "{m}"
        );
        // at most RAM_MIB_MAX
        let (m2, _) = fit_services_ram(&m, &res(&[4_000_000]), false).unwrap();
        assert!(m2.contains("\n  ram_mib: 8192   # "), "{m2}");
        assert!(fit_services_ram(&m2, &res(&[4_000_000]), false).is_none());
        // the import's own comment: its number is the sum of its guesses, the room is ram_mib
        let imp = "name: tw\nguest:\n  ram_mib: 1280   # a guess: 1152 MiB for the services and the kernel; raise it if a service runs out\n";
        let (i, _) = fit_services_ram(imp, &res(&[945_372, 179_000]), true).unwrap();
        assert!(
            i.contains("\n  ram_mib: 2560   # 2560 MiB for the services"),
            "{i}"
        );
        // a run that ended as a SPIN at the import's guess: the room doubles, once
        const SPIN: &str = "ERROR workload: SPIN (guest loops without exits; run invalid)";
        let (sp, said) = ram_after_starved(imp, SPIN).unwrap();
        assert!(sp.contains("\n  ram_mib: 2560   # 2560 MiB for the services and the kernel (hydo onboard --auto: the run without faults ended as a SPIN"), "{sp}");
        assert!(said.starts_with("the run ended as a SPIN"), "{said}");
        assert!(ram_after_starved(&sp, SPIN).is_none());
        // ... and a measure after it replaces its reason
        let (sp2, _) = fit_services_ram(&sp, &res(&[945_372, 1_172_988]), false).unwrap();
        assert!(sp2.contains("\n  ram_mib: 3584   # 3584 MiB for the services and the kernel (hydo onboard --auto: the services used about 2069 MiB in the run without faults, and a restart needs that room again; it was 2560)\n"), "{sp2}");
        let (ms, _) = ram_after_starved(mac, SPIN).unwrap();
        assert!(
            ms.contains("\n  ram_mib: 6656   # 2560 MiB for the services"),
            "{ms}"
        );
        assert!(ram_after_starved(&ms, SPIN).is_none());
        // Milestone 472 (tentative number): only a SPIN at the import's guess raises it first
        assert!(ram_first(
            imp,
            "ERROR workload: SPIN (guest loops without exits; run invalid)"
        ));
        assert!(!ram_first(imp, "ERROR service start (server)"));
        // ... and an exit budget used up (Milestone 472, tentative number)
        let (eb, said) = ram_after_starved(imp, "ERROR workload: exit budget exhausted").unwrap();
        assert!(eb.contains("\n  ram_mib: 2560   # 2560 MiB for the services and the kernel (hydo onboard --auto: the run without faults used up the engine's exit budget"), "{eb}");
        assert!(
            said.starts_with("the run used up the engine's exit budget"),
            "{said}"
        );
        assert!(ram_first(imp, "ERROR workload: exit budget exhausted"));
        assert!(!ram_first(
            &sp,
            "ERROR workload: SPIN (guest loops without exits; run invalid)"
        ));
        // services that fit, no resources, no ram_mib: nothing
        assert!(fit_services_ram(y, &res(&[300_000]), true).is_none());
        assert!(fit_services_ram(y, &serde_json::json!({}), true).is_none());
        assert!(fit_services_ram("name: a\nservices: []\n", &res(&[2_000_000]), true).is_none());
    }

    /// Milestone 487 (tentative number): a new manifest's guest far above what it used in the run
    /// without faults goes down, and keeps the services' room that a restart needs.
    #[test]
    fn a_guest_far_above_its_use_goes_down() {
        // MemTotal 2,960 MiB, the guest used `used` MiB, the services `rss` KiB of it
        let res = |used: u64, rss: u64| -> Value {
            serde_json::json!({"accounts": [{"at": "end",
                "services": [{"service": "x", "rss_kib": rss}],
                "memory": {"total_kib": 2_960 * 1024, "available_kib": (2_960 - used) * 1024}}]})
        };
        let imp = "name: a\nguest:\n  ram_mib: 3072   # a guess: 896 MiB for the services and the kernel; raise it if a service runs out\n  clock_start: 1\nservices: []\n";
        let (t, said) = lower_ram(imp, &res(700, 300_000), None).unwrap();
        // 700 + the kernel's 112 + a room of 256 -> 1,280
        assert!(
            t.contains("\nguest:\n  ram_mib: 1280   # 1280 MiB for the services and the kernel (hydo onboard --auto: lowered from 3072: the guest used 700 MiB in the run without faults; a smaller guest makes each run faster)\n  clock_start: 1\n"),
            "{t}"
        );
        assert!(said.contains("guest.ram_mib 3072 -> 1280"), "{said}");
        // the services' measure after it does not raise it again
        assert!(fit_services_ram(&t, &res(700, 300_000), false).is_none());
        // ... a guest that then starves goes up again
        let (up, _) = ram_after_starved(
            &t,
            "ERROR workload: SPIN (guest loops without exits; run invalid)",
        )
        .unwrap();
        assert!(
            up.contains("\n  ram_mib: 2560   # 2560 MiB for the services"),
            "{up}"
        );
        // services that need their room keep it: 1,000 MiB resident need 1,792 of the room
        let (t2, _) = lower_ram(imp, &res(1_100, 1_024_000), None).unwrap();
        assert!(t2.contains("\n  ram_mib: 1792   # 1792 MiB"), "{t2}");
        // a root that unpacks at boot decides when it needs more
        let (t3, _) = lower_ram(imp, &res(700, 300_000), Some((800, 220))).unwrap();
        let boot = hydo_build::oci::ram_for_initramfs(800, 220).div_ceil(256) * 256;
        assert!(t3.contains(&format!("\n  ram_mib: {boot}   #")), "{t3}");
        // near its use, without a reading or a ram_mib: line: nothing
        assert!(lower_ram(imp, &res(2_200, 300_000), None).is_none());
        assert!(lower_ram(imp, &serde_json::json!({"accounts": []}), None).is_none());
        assert!(lower_ram("name: a\nservices: []\n", &res(700, 300_000), None).is_none());
    }

    /// Milestone 451 (tentative number): a first start that fills a root in guest RAM gets an
    /// overlay on the data disk, and a larger data disk.
    #[test]
    fn a_full_root_in_ram_gets_an_overlay() {
        let y = "name: nc\ndata:\n  size_mib: 1024   # the data disk: every volume lives here (the fault target)\n  dirs: [vol/a]\n\nservices:\n  - name: db\n    image_ref: x\n  - name: nextcloud\n    image_ref: y\n    port: 80\n";
        assert!(no_space("nextcloud | rsync: write failed on \"/app/www/public/x\": No space left on device (28)"));
        assert!(!no_space("all good"));
        let (t, said) = add_overlay_on_full_root(y, "nextcloud").unwrap();
        assert!(
            t.contains("\n  - name: nextcloud\n    writable: overlay   # hydo onboard --auto"),
            "{t}"
        );
        assert!(
            t.contains("\ndata:\n  size_mib: 3072   # the data disk"),
            "{t}"
        );
        assert!(t.contains("\n  dirs: [vol/a]\n"), "{t}");
        assert!(!t.contains("name: db\n    writable"), "{t}");
        assert_eq!(
            said,
            "nextcloud: writable: overlay, data.size_mib 1024 -> 3072"
        );
        // once, and only for a service that is there
        assert!(add_overlay_on_full_root(&t, "nextcloud").is_none());
        assert!(add_overlay_on_full_root(y, "nope").is_none());
        // the last service, and a manifest without data:
        let (t2, said2) =
            add_overlay_on_full_root("services:\n  - name: a\n    image: x.tar\n", "a").unwrap();
        assert_eq!(t2, "services:\n  - name: a\n    writable: overlay   # hydo onboard --auto: its first start found no room in its root, which the Mac engine keeps in guest RAM; its writes go to an overlay on the data disk\n    image: x.tar\n");
        assert_eq!(said2, "a: writable: overlay");
        // a service that is not an image service
        assert!(add_overlay_on_full_root("services:\n  - name: a\n    cmd: x\n", "a").is_none());
    }

    /// Milestone 499 (tentative number): a password of a Compose secret, mounted from the root's
    /// texts, is the database's password for hydo-sql (Wakapi's `POSTGRES_PASSWORD_FILE`).
    #[test]
    fn a_secret_file_of_the_root_gives_its_variable() {
        let y = "name: a\nroot:\n  text:\n    /etc/hydo/compose/secret/db_password: \"pw1\"   # x\n    /etc/hosts: |\n      127.0.0.1 localhost\nservices:\n  - name: db\n    image_ref: \"postgres:17\"\n    env:\n      POSTGRES_USER: \"wakapi\"\n      POSTGRES_PASSWORD_FILE: \"/run/secrets/db_password\"\n    mounts:\n      - {src: /etc/hydo/compose/secret/db_password, dst: /run/secrets/db_password}\n";
        let s = services(y).unwrap();
        assert!(
            s[0].env
                .contains(&("POSTGRES_PASSWORD".to_string(), "pw1".to_string())),
            "{:?}",
            s[0].env
        );
        assert!(sql_of(&s[0])
            .unwrap()
            .1
            .starts_with("postgres://wakapi:pw1@"));
    }

    /// Milestone 499 (tentative number): `guest.cpu: v3` after a SIGILL, in the guest block or
    /// a new one, once.
    #[test]
    fn a_guest_key_goes_into_the_guest_block() {
        let y = "name: a\nguest:\n  ram_mib: 1024\n\nservices:\n  - name: s\n";
        let t = set_guest_key(y, "cpu", "v3", "why").unwrap();
        assert!(
            t.contains("guest:\n  cpu: v3   # why\n  ram_mib: 1024\n"),
            "{t}"
        );
        assert!(set_guest_key(&t, "cpu", "v3", "why").is_none());
        let t = set_guest_key("name: a\nservices:\n  - name: s\n", "cpu", "v3", "why").unwrap();
        assert!(
            t.contains("name: a\nguest:\n  cpu: v3   # why\n\nservices:"),
            "{t}"
        );
    }

    #[test]
    fn a_disk_larger_than_hvx_maps_is_fitted() {
        let y = "name: n8n\ndata:\n  size_mib: 1536   # the data disk: every volume lives here (the fault target)\n  dirs: [vol/a]\n\nroot:\n  text: x\n";
        let r = "hydo-build: the disk would be about 4353 MiB (1 MiB of partition table, the root partition of 2816 MiB (1.3 times its content of about 2132 MiB: postgres: 465 MiB; n8n: 1585 MiB, and hydo's own files of 83 MiB) and data.size_mib 1536), more than the 4096 MiB that the hvx engine maps: it refuses";
        let (t, said) = fit_disk(y, r).unwrap();
        assert!(
            t.contains("data:\n  size_mib: 1024   # the data disk"),
            "{t}"
        );
        assert!(t.contains("\n  dirs: [vol/a]\n\nroot:\n  text: x\n"), "{t}");
        assert!(said.contains("data.size_mib 1536 -> 1024"), "{said}");
        // a root of 1.3 times 3300 MiB passes on its own: the data disk goes to 256 MiB, the
        // root to what is left, and that is at least 1.08 times the content
        let r2 = "the disk would be about 4800 MiB (1 MiB of partition table, the root partition of 4290 MiB (1.3 times its content of about 3300 MiB: a; and hydo's own files of 83 MiB) and data.size_mib 512), more than the 4096 MiB that the hvx engine maps";
        let y2 = y.replace("1536", "512");
        let (t, said) = fit_disk(&y2, r2).unwrap();
        assert!(t.contains("size_mib: 256   #"), "{t}");
        assert!(
            t.contains("root:\n  size_mib: 3808   # at least 1.08"),
            "{t}"
        );
        assert!(said.contains("root.size_mib 3808"), "{said}");
        // too big for any fit, and another refusal
        assert!(fit_disk(&y2, &r2.replace("3300", "3700")).is_none());
        assert!(fit_disk(y, "hydo-build: something else").is_none());
        // Milestone 499 (tentative number): the second fit, after a retry's writable layer
        // (Linkwarden's), on the line that the first fit wrote
        let (t1, _) = fit_disk(y, r).unwrap();
        let r3 = "hydo-build: the disk would be about 4161 MiB (1 MiB of partition table, the root partition of 3136 MiB (1.3 times its content of about 2373 MiB: postgres: 301 MiB; linkwarden: 1852 MiB; meilisearch: 138 MiB, and hydo's own files of 83 MiB), data.size_mib 1024 and 256 MiB of the writable services' layers), more than the 4096 MiB that the hvx engine maps: it refuses the image at the boot";
        let (t3, said) = fit_disk(&t1, r3).unwrap();
        assert!(
            t3.contains("data:\n  size_mib: 768   # the data disk"),
            "{t3}"
        );
        assert!(said.contains("data.size_mib 1024 -> 768"), "{said}");
    }

    /// Milestone 432 (tentative number): the build check's folder that the image gives to the
    /// service's user becomes a tmpfs of that service in hydo.yaml, beside its other mounts or
    /// as its first; another service and another warning stay as they are.
    #[test]
    fn a_folder_of_the_services_user_gets_a_tmpfs() {
        let y = "services:\n  - name: web\n    image_ref: \"m\"\n    mounts:\n      - {src: /etc/hosts, dst: /etc/hosts}\n  - name: sidekiq\n    image_ref: \"m\"\n  - name: db\n    image_ref: \"p\"\n    mounts:\n      - {tmpfs: true, dst: /run}\nworkload:\n  steps: 20\n";
        let check = "hydo-build: warning: services: web: its image's build gives /opt/mastodon/public/system to the user mastodon that it runs as; its image's build gives /opt/mastodon/tmp to the user mastodon that it runs as, so its programs likely write there, but ...\nhydo-build: warning: services: sidekiq: its image's build gives /opt/mastodon/tmp to the user mastodon that it runs as, so ...\nhydo-build: warning: services: db: its image declares the volume /var/lib/postgresql/data, so ...\n";
        let (t, said) = add_owned_mounts(y, check).unwrap();
        assert!(t.contains("    mounts:\n      - {tmpfs: true, dst: /opt/mastodon/public/system, copy_up: true}   # hydo onboard --auto: the image's build gives it to the service's user, who writes there\n      - {tmpfs: true, dst: /opt/mastodon/tmp, copy_up: true}   # hydo onboard --auto"), "{t}");
        assert!(t.contains("      - {src: /etc/hosts, dst: /etc/hosts}\n  - name: sidekiq\n    image_ref: \"m\"\n    mounts:\n      - {tmpfs: true, dst: /opt/mastodon/tmp, copy_up: true}   # hydo onboard --auto: the image's build gives it to the service's user, who writes there\n  - name: db\n"), "{t}");
        assert!(t.contains("  - name: db\n    image_ref: \"p\"\n    mounts:\n      - {tmpfs: true, dst: /run}\nworkload:\n"), "{t}");
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(
            said[0].starts_with("web: a tmpfs at /opt/mastodon/public/system"),
            "{said:?}"
        );
        // a service that is the last of the file, without mounts
        let (t, _) =
            add_owned_mounts("services:\n  - name: web\n    image_ref: \"m\"", check).unwrap();
        assert!(t.ends_with("    image_ref: \"m\"\n    mounts:\n      - {tmpfs: true, dst: /opt/mastodon/public/system, copy_up: true}   # hydo onboard --auto: the image's build gives it to the service's user, who writes there\n      - {tmpfs: true, dst: /opt/mastodon/tmp, copy_up: true}   # hydo onboard --auto: the image's build gives it to the service's user, who writes there\n"), "{t}");
        assert!(add_owned_mounts(
            y,
            "hydo-build: warning: services: db: its image declares the volume /x, so"
        )
        .is_none());
    }

    /// Milestone 463 (tentative number): the build check's folder that the Rails server makes at
    /// its start becomes a tmpfs of that service before the first run, so that `--auto` needs no
    /// second build (Chatwoot's rails and /app/tmp).
    #[test]
    fn the_rails_servers_tmp_folder_gets_a_tmpfs() {
        let y = "services:\n  - name: rails\n    image_ref: \"c\"\n    mounts:\n      - {tmpfs: true, dst: /run, copy_up: true}\n  - name: sidekiq\n    image_ref: \"c\"\nworkload:\n  steps: 20\n";
        let check = "hydo-build: warning: services: rails: its command starts the Rails server, which makes /app/tmp at its start (tmp/cache, tmp/pids and tmp/sockets), so its programs likely write there, but an image service's root is read-only and no mount of the service covers it: the service would fail at its first write. Give it a mount there, for example `- {tmpfs: true, dst: /app/tmp, copy_up: true}` (or a storage directory for data that must last), or `writable: true`\n";
        let (t, said) = add_owned_mounts(y, check).unwrap();
        assert!(t.contains("  - name: rails\n    image_ref: \"c\"\n    mounts:\n      - {tmpfs: true, dst: /app/tmp, copy_up: true}   # hydo onboard --auto: the Rails server makes it at its start\n      - {tmpfs: true, dst: /run, copy_up: true}\n  - name: sidekiq\n    image_ref: \"c\"\nworkload:\n"), "{t}");
        assert_eq!(
            said,
            ["rails: a tmpfs at /app/tmp, which the Rails server makes at its start (hydo/hydo.yaml)"]
        );
        // the retry after a failed run finds the folder's mount and adds none
        assert!(t.contains("dst: /app/tmp,"));
    }

    /// Milestone 432 (tentative number): a clean run's errors of a read-only root name the folder
    /// and the mount line to add.
    #[test]
    fn read_only_errors_name_the_mount_to_add() {
        let logs = "sidekiq | Errno::EROFS: Read-only file system @ rb_sysopen - /opt/mastodon/tmp/sidekiq_process_has_started_and_will_begin_processing_jobs\nweb | Error: EROFS: read-only file system, open '/app/public/uploads/a.png'\napp | OSError: [Errno 30] Read-only file system: '/var/cache/app'\nnginx | mkdir() \"/var/cache/nginx/client_temp\" failed (30: Read-only file system)\nx | touch: /srv/data/x.lock: Read-only file system\nsidekiq | Errno::EROFS: Read-only file system @ rb_sysopen - /opt/mastodon/tmp/other.pid\n";
        let h = read_only_hints(logs);
        let dirs: Vec<&str> = h
            .iter()
            .map(|l| {
                l.split(" on its")
                    .next()
                    .unwrap()
                    .trim_start_matches("a program wrote to ")
            })
            .collect();
        assert_eq!(
            dirs,
            [
                "/opt/mastodon/tmp",
                "/app/public/uploads",
                "/var/cache/app",
                "/var/cache/nginx",
                "/srv/data"
            ],
            "{h:?}"
        );
        assert!(h[0].contains("add `- {tmpfs: true, dst: /opt/mastodon/tmp, copy_up: true}` to that service's mounts:"), "{}", h[0]);
        assert!(read_only_hints("all good\n").is_empty());
        // Milestone 437 (tentative number): the folder of scratch files that holds it
        assert_eq!(scratch_root("/app/tmp/pids"), "/app/tmp");
        assert_eq!(scratch_root("/opt/mastodon/tmp"), "/opt/mastodon/tmp");
        assert_eq!(scratch_root("/app/public/uploads"), "/app/public/uploads");
        assert_eq!(scratch_root("/run/app"), "/run/app");
        let m = "format: 1\nname: x\nservices:\n  - name: rails\n    image_ref: \"r\"\n  - name: redis\n    image_ref: \"redis\"\n";
        assert_eq!(
            verdict_service("ERROR service start (rails)", m).as_deref(),
            Some("rails")
        );
        assert_eq!(verdict_service("VIOLATION writes", m), None);
        let t = add_tmpfs(m, "rails", &["/app/tmp"], "why").unwrap();
        assert!(
            t.contains("  - name: rails\n    image_ref: \"r\"\n    mounts:\n      - {tmpfs: true, dst: /app/tmp, copy_up: true}   # why\n  - name: redis\n"),
            "{t}"
        );
    }

    /// Milestone 427: a Kafka node configured by a properties file of the repository is driven
    /// on its client listener, not on the controller's.
    #[test]
    fn kafka_listeners_from_a_properties_file() {
        let top = std::env::temp_dir().join(format!("hydo-kprops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(top.join("conf")).unwrap();
        std::fs::write(
            top.join("conf/server.properties"),
            "process.roles=broker,controller\nlisteners=CONTROLLER://:9093,PLAINTEXT://:9092\ncontroller.listener.names=CONTROLLER\n",
        )
        .unwrap();
        let s = Svc {
            name: "n1".into(),
            image: "apache/kafka:4.4.0".into(),
            port: Some(9093),
            addr: Some("10.89.0.11".into()),
            ..Default::default()
        };
        let (_, ready, _) = broker_of(&s, std::slice::from_ref(&s), &top).unwrap();
        assert_eq!(ready, "hydo-drive ready kafka 10.89.0.11:9092");
        let _ = std::fs::remove_dir_all(&top);
    }

    /// Milestone 427: the other members of a Kafka cluster start without waiting for the
    /// readiness of the one before them, once, and not where the service has its own.
    #[test]
    fn kafka_members_start_together() {
        let m = "services:\n  - name: n1\n    ready: \"true\"\n  - name: n2\n    ready: \"true\"\n  - name: n3\n    start_after: ready\n    ready: \"true\"\nworkload:\n  steps: 20\n";
        let ready: Vec<(String, String)> = ["n1", "n2", "n3"]
            .iter()
            .map(|n| (n.to_string(), format!("hydo-drive ready kafka {n}:9092")))
            .collect();
        let out = rewrite(
            m,
            &ready,
            &["n2".into(), "n3".into()],
            60,
            true,
            false,
            false,
        );
        assert_eq!(out.matches("start_after: started").count(), 1, "{out}");
        assert!(out.contains("ready kafka n2:9092\"   # hydo-drive's probe of its protocol\n    ready_timeout: 120\n    start_after: started"), "{out}");
        assert_eq!(out.matches("start_after:").count(), 2, "{out}");
    }

    #[test]
    fn a_store_with_a_replica() {
        let g = generate(IMPORTED, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("resource r0 redis 10.89.0.11:6379\n  service df1\n  ack save\n  replica 10.89.0.12:6379\n"), "{}", g.plan);
        assert!(g
            .files
            .iter()
            .any(|(p, _)| p == "checks/eventually_drive_replicas"));
        let m = &g.manifest;
        assert!(
            !m.contains("invariants:") && !m.contains("echo TODO") && !m.contains("TODO"),
            "{m}"
        );
        assert!(m.contains("  steps: 20\n  timeout: 300\n"), "{m}");
        assert!(
            m.contains("    ready: \"hydo-drive ready redis 10.89.0.11:6379\""),
            "{m}"
        );
        assert!(m.contains("    ready: \"pg_isready\""), "{m}");
        assert!(m.contains("faults: [kill, cut]\ntest:"), "{m}");
        assert!(m.contains("final: hydo-drive readback"));
        assert!(m.contains("  clock_after_cut: 60"));
        let v = hydo_manifest::yaml::parse_yaml(m, "m").unwrap();
        assert_eq!(
            v["checks"][0]["claims"]["acked_outcome"]["effect"],
            "recorded"
        );
        assert_eq!(v["test"]["command_timeout"], 120);
        assert!(g.said.iter().any(|l| l.starts_with("db: PostgreSQL")));
        let conf = &g
            .files
            .iter()
            .find(|(p, _)| p == "workload/helper_sql.conf")
            .unwrap()
            .1;
        assert!(
            conf.contains("dialect postgres\nendpoint db postgres://postgres@127.0.0.1:5432/postgres?sslmode=disable primary\n"),
            "{conf}"
        );
        assert!(g.files.iter().any(|(p, _)| p == "checks/final_sql_set"));
    }

    const APPS: &str = "format: 1\nname: apps\nservices:\n  - name: db\n    image_ref: \"mariadb:11\"\n    port: 3306\n    env:\n      MARIADB_USER: app\n      MARIADB_PASSWORD: \"p@ss\"\n      MARIADB_DATABASE: appdb\n  - name: directus\n    image_ref: \"directus/directus:12.7.0\"\n    addr: 10.89.0.5\n    port: 8055\n    env:\n      ADMIN_EMAIL: a@b.c\n      ADMIN_PASSWORD: pw\n    ready: \"true\"\n  - name: paperless\n    image_ref: \"ghcr.io/paperless-ngx/paperless-ngx:2.20\"\n    port: 8000\n    env:\n      PAPERLESS_ADMIN_USER: admin\n      PAPERLESS_ADMIN_PASSWORD: secret\n  - name: js\n    image_ref: \"nats:2.12\"\n    cmd: [nats-server, \"-js\", \"-sd\", /data]\n    port: 4222\n  - name: s3\n    image_ref: \"minio/minio:RELEASE.2025\"\n    cmd: [minio, server, /data]\n    port: 9000\n    env:\n      MINIO_ROOT_USER: ak\n      MINIO_ROOT_PASSWORD: sk12345678\n  - name: kafka\n    image_ref: \"apache/kafka:4.1.0\"\n    env:\n      KAFKA_ADVERTISED_LISTENERS: \"PLAINTEXT_HOST://localhost:9092,PLAINTEXT://kafka:29092\"\n";

    /// Milestone 560 (tentative number): the promises of the repository's schema and code become
    /// hydo/promises.yaml and checks, with the endpoint of the generated helper_sql.conf; a
    /// promise of confidence low stays in promises.yaml only.
    #[test]
    fn promise_mining_writes_its_checks() {
        let top =
            std::env::temp_dir().join(format!("hydo-autogen-promises-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(top.join("db/migrations")).unwrap();
        std::fs::create_dir_all(top.join("src")).unwrap();
        std::fs::write(
            top.join("db/migrations/001_init.sql"),
            "CREATE TABLE forms (id serial PRIMARY KEY, max_submissions_count int);\nCREATE TABLE form_submissions (id serial PRIMARY KEY, form_id int REFERENCES forms (id));\nCREATE TABLE products (id serial PRIMARY KEY, stock int NOT NULL);\n",
        )
        .unwrap();
        std::fs::write(
            top.join("src/forms.js"),
            "if (form.max_submissions_count <= form.submissions_count) closed();\n",
        )
        .unwrap();
        let m = "format: 1\nname: app\nservices:\n  - name: db\n    image_ref: \"postgres:16\"\n    addr: 10.89.0.12\n    port: 5432\n    env:\n      POSTGRES_PASSWORD: pw\n  - name: app\n    image_ref: \"acme/forms:1\"\n    addr: 10.89.0.11\n    port: 3000\n";
        let g = generate(m, &top).unwrap();
        let file = |n: &str| g.files.iter().find(|(p, _)| p == n).map(|(_, t)| t.clone());
        let review = file("promises.yaml").expect("promises.yaml");
        assert!(
            review.contains("id: promise_child_limit_forms_max_submissions_count_form_submissions"),
            "{review}"
        );
        assert!(
            review.contains("id: promise_not_negative_products_stock"),
            "{review}"
        );
        let check = file(
            "checks/eventually_promise_child_limit_forms_max_submissions_count_form_submissions",
        )
        .expect("the medium promise's check");
        assert!(
            check.starts_with("#!/bin/sh\n# hydo: within=120 after=commands\n"),
            "{check}"
        );
        assert!(
            check.contains("hydo-sql none 'db' 'SELECT p.\"id\""),
            "{check}"
        );
        assert!(
            file("checks/eventually_promise_not_negative_products_stock").is_none(),
            "a low promise is no check"
        );
        assert!(
            g.said
                .iter()
                .any(|l| l.starts_with("promise mining: 2 promises")),
            "{:?}",
            g.said
        );
        let _ = std::fs::remove_dir_all(&top);
    }

    /// A helper_sql.conf without workloads (the endpoints of SQL checks) is no resource.
    #[test]
    fn endpoints_alone_drive_nothing() {
        let d = std::env::temp_dir().join(format!("hydo-autogen-endpoints-{}", std::process::id()));
        std::fs::create_dir_all(d.join("workload")).unwrap();
        std::fs::write(
            d.join("workload/helper_sql.conf"),
            "dialect postgres\nendpoint db postgres://u@h:5432/d primary\nworkloads \n",
        )
        .unwrap();
        assert!(!folder_has_resource(&d));
        std::fs::write(
            d.join("workload/helper_sql.conf"),
            "dialect postgres\nendpoint db postgres://u@h:5432/d primary\nworkloads set bank\n",
        )
        .unwrap();
        assert!(folder_has_resource(&d));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sql_brokers_and_web_apps() {
        let g = generate(APPS, Path::new("/nonexistent")).unwrap();
        assert!(g.needs.is_none());
        let conf = &g
            .files
            .iter()
            .find(|(p, _)| p == "workload/helper_sql.conf")
            .unwrap()
            .1;
        assert!(
            conf.contains(
                "dialect mysql\nendpoint db app:p@ss@tcp(127.0.0.1:3306)/appdb primary\n"
            ),
            "{conf}"
        );
        let p = &g.plan;
        for want in [
            "resource r0 nats 127.0.0.1:4222\n  service js\n  stream hydo 1\n",
            "resource r1 s3 127.0.0.1:9000\n  service s3\n  bucket hydo\n  keys ak sk12345678\n",
            "resource r2 kafka 127.0.0.1:29092\n  service kafka\n  topic hydo 1\n",
            "resource r3 http 10.89.0.5:8055\n  service directus\n  login POST /auth/login {\"email\":\"a@b.c\",\"password\":\"pw\"}\n  token json data.access_token\n",
            "  header Authorization: Basic YWRtaW46c2VjcmV0\n  write POST /api/documents/post_document/ multipart title={v} document=@{id}.txt\n",
            "settle 120\n",
        ] {
            assert!(p.contains(want), "{want}\n{p}");
        }
        assert!(
            g.manifest
                .contains("ready: \"hydo-drive ready http 10.89.0.5:8055 /server/ping\""),
            "{}",
            g.manifest
        );
        // hydo-drive reads the plan the generator writes
        let dir = std::env::temp_dir().join(format!("hydo-autogen-{}", std::process::id()));
        write(&g, &dir).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &str| std::fs::metadata(dir.join(p)).unwrap().permissions().mode() & 0o111;
        assert_eq!(mode("workload/helper_sql.conf"), 0);
        assert_ne!(mode("workload/parallel_driver_sql_set_add"), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_operations_of_real_findings() {
        // Milestone 429: Directus's list and count, Kafka's documented loss, Mattermost's posts
        // with header changes and the channel's count, n8n's jobs
        let t = format!("{APPS}  - name: mm\n    image_ref: \"mattermost/mattermost-team-edition:12.1.0\"\n    port: 8065\n  - name: n8n\n    image_ref: \"n8nio/n8n:2.49.9\"\n    port: 5678\n");
        let g = generate(&t, Path::new("/nonexistent")).unwrap();
        let p = &g.plan;
        for want in [
            "  topic hydo 1\n  documented cut Kafka does not call fsync by default",
            "  read /items/hydo_items/{sid}\n  list /items/hydo_items?limit=-1&fields=id,v&meta=total_count\n  count meta.total_count\n",
            "  keep channel id\n  write POST /api/v4/posts {\"channel_id\":\"{channel}\",\"message\":\"{v}\"}\n",
            "  patch PUT /api/v4/channels/{channel}/patch {\"header\":\"{v}\"}\n  aggregate /api/v4/channels/{channel} total_msg_count\n  children /api/v4/channels/{channel}/posts?per_page=200 order\n",
            "  keep wf data.id\n  keep wfv data.versionId\n  setup POST /rest/workflows/{wf}/activate {\"versionId\":\"{wfv}\"}\n  job POST /webhook/hydo-drive {\"item\":\"{id}\"}\n  jid json executionId\n  status /rest/executions/{jid}\n  done data.status success error crashed canceled\n  ends 240\n",
        ] {
            assert!(p.contains(want), "{want}\n{p}");
        }
        // hydo-drive's parser takes the plan
        let dir = std::env::temp_dir().join(format!("hydo-autogen-ops-{}", std::process::id()));
        write(&g, &dir).unwrap();
        let names: Vec<&str> = g.files.iter().map(|(p, _)| p.as_str()).collect();
        for f in [
            "workload/parallel_driver_drive_list",
            "workload/parallel_driver_drive_patch",
            "workload/parallel_driver_drive_job",
            "checks/eventually_drive_jobs",
            "known-findings.yaml",
        ] {
            assert!(names.contains(&f), "{f}: {names:?}");
        }
        let jobs = std::fs::read_to_string(dir.join("checks/eventually_drive_jobs")).unwrap();
        assert!(
            jobs.contains("# hydo: within=240 after=heal poll=5\n"),
            "{jobs}"
        );
        let kf = std::fs::read_to_string(dir.join("known-findings.yaml")).unwrap();
        let parsed = hydo_manifest::known_findings::parse(&kf, "known-findings.yaml").unwrap();
        assert_eq!(parsed.accepted.len(), 1);
        assert_eq!(parsed.accepted[0].key, documented_key("r2"));
        assert!(
            parsed.accepted[0]
                .reason
                .contains("hardware-and-os.md: \"We recommend"),
            "{kf}"
        );
        // the key that the explorer gives the assertion's violation
        assert_eq!(
            documented_key("r2"),
            hydo_explore::findkey::of_verdict(
                "VIOLATION assertion drive.r7.documented_loss",
                &[hydo_results::Finding {
                    kind: hydo_results::kind::ASSERTION.into(),
                    status: hydo_results::status::VIOLATION.into(),
                    ..Default::default()
                }]
            )
            .unwrap()
            .2
        );
        let _ = std::fs::remove_dir_all(&dir);
        let y = &g.manifest;
        assert!(y.contains("  faults_file: true"), "{y}");
        assert!(y.contains("\n  first_records: true "), "{y}");
        // a manifest without documented losses keeps its guest section
        let g = generate(
            "format: 1\nname: x\nguest:\n  ram_mib: 512\nservices:\n  - name: c\n    image_ref: redis:7\n    port: 6379\n",
            Path::new("/nonexistent"),
        )
        .unwrap();
        assert!(
            !g.manifest.contains("faults_file")
                && !g.files.iter().any(|(p, _)| p == "known-findings.yaml")
        );
    }

    #[test]
    fn a_web_apps_database_is_driven_through_the_app() {
        let t = "format: 1\nname: x\nservices:\n  - name: postgres\n    image_ref: postgres:16\n    port: 5432\n    env:\n      POSTGRES_PASSWORD: pw\n  - name: n8n\n    image_ref: n8nio/n8n:2.49.9\n    port: 5678\n    env:\n      DB_POSTGRESDB_HOST: postgres\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        assert!(
            !g.files.iter().any(|(p, _)| p.contains("sql")),
            "{:?}",
            g.said
        );
        assert!(
            g.said
                .iter()
                .any(|l| l.starts_with("postgres: no workload of its own: n8n writes to it")),
            "{:?}",
            g.said
        );
        let m = "format: 1\nname: x\nservices:\n  - name: db\n    image_ref: postgres:16\n    port: 5432\n    env:\n      POSTGRES_PASSWORD: pw\n  - name: mm\n    image_ref: mattermost/mattermost-team-edition:12.1.0\n    port: 8065\n    env:\n      MM_SQLSETTINGS_DATASOURCE: \"postgres://u:p@db:5432/mm?sslmode=disable\"\n";
        let g = generate(m, Path::new("/nonexistent")).unwrap();
        assert!(
            !g.files.iter().any(|(p, _)| p.contains("sql")),
            "{:?}",
            g.said
        );
    }

    /// Milestone 434: Rocket.Chat signs in with two headers from its login answer, sends
    /// messages to GENERAL, and gets the admin and the settings in its environment; MongoDB and
    /// NATS are driven through it.
    #[test]
    fn rocketchat_through_its_api() {
        let m = "format: 1\nname: rc\nservices:\n  - name: mongodb\n    image_ref: \"mongodb/mongodb-community-server:8.2-ubi8\"\n    port: 27017\n    addr: 10.89.0.11\n  - name: nats\n    image_ref: \"nats:2.11-alpine\"\n    port: 4222\n    addr: 10.89.0.12\n  - name: rocketchat\n    image_ref: \"docker.io/rocketchat/rocket.chat:9.0.1\"\n    port: 3000\n    addr: 10.89.0.13\n    ready: \"nc -z -w 2 10.89.0.13 3000\"\n    env:\n      MONGO_URL: \"mongodb://mongodb:27017/rocketchat?replicaSet=rs0\"\n      ADMIN_USERNAME: \"boss\"\nworkload:\n  steps: 20\n";
        let g = generate(m, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("resource r0 http 10.89.0.13:3000\n  service rocketchat\n  login POST /api/v1/login {\"user\":\"boss\",\"password\":\"hydo-drive-pass-1\"}\n  token json data.userId as X-User-Id\n  token json data.authToken as X-Auth-Token\n  write POST /api/v1/chat.sendMessage {\"message\":{\"_id\":\"{id}\",\"rid\":\"GENERAL\",\"msg\":\"{v}\"}}\n  sid client\n  read /api/v1/chat.getMessage?msgId={id}\n  aggregate /api/v1/channels.info?roomId=GENERAL channel.msgs\n  children /api/v1/channels.messages?roomId=GENERAL&count=1000 messages\n"), "{}", g.plan);
        assert_eq!(g.plan.matches("\nresource ").count(), 1, "{}", g.plan);
        // the admin's name stays, and the rest is added once
        assert!(
            g.manifest.contains("      ADMIN_USERNAME: \"boss\"\n"),
            "{}",
            g.manifest
        );
        assert!(
            !g.manifest.contains("ADMIN_USERNAME: \"hydodrive\""),
            "{}",
            g.manifest
        );
        assert!(
            g.manifest
                .contains("      ADMIN_PASS: \"hydo-drive-pass-1\"   # hydo onboard --auto: "),
            "{}",
            g.manifest
        );
        assert_eq!(
            g.manifest
                .matches("OVERWRITE_SETTING_API_Enable_Rate_Limiter")
                .count(),
            1
        );
        assert!(
            g.manifest
                .contains("hydo-drive ready http 10.89.0.13:3000 /api/info"),
            "{}",
            g.manifest
        );
    }

    /// Milestone 432 (tentative number): Mastodon's web service is driven through its API with a
    /// token that a first command makes in its image; Sidekiq (the image's port, its own command) and the streaming
    /// service get nothing of their own, and PostgreSQL is driven through Mastodon.
    #[test]
    fn mastodon_through_its_api() {
        let m = "format: 1\nname: m\nservices:\n  - name: db\n    image_ref: \"postgres:14-alpine\"\n    port: 5432\n    addr: 10.89.0.11\n    env:\n      POSTGRES_HOST_AUTH_METHOD: \"trust\"\n  - name: redis\n    image_ref: \"redis:7-alpine\"\n    port: 6379\n    addr: 10.89.0.12\n  - name: web\n    image_ref: \"ghcr.io/mastodon/mastodon:v5.0.2\"\n    port: 3000\n    addr: 10.89.0.13\n    ready: \"nc -z -w 2 10.89.0.13 3000\"\n    env:\n      LOCAL_DOMAIN: \"mastodon.test\"\n      DB_HOST: \"db\"\n      REDIS_HOST: \"redis\"\n  - name: streaming\n    image_ref: \"ghcr.io/mastodon/mastodon-streaming:v5.0.2\"\n    port: 4000\n    env:\n      DB_HOST: \"db\"\n  - name: sidekiq\n    image_ref: \"ghcr.io/mastodon/mastodon:v5.0.2\"\n    cmd: [bundle, exec, sidekiq]\n    port: 3000\n    env:\n      DB_HOST: \"db\"\nworkload:\n  steps: 20\n";
        let g = generate(m, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("resource r0 http 10.89.0.13:3000\n  service web\n  header Authorization: Bearer hydo-drive-0123456789abcdef\n  header X-Forwarded-Proto: https\n  setup POST /api/v1/statuses {\"status\":\"hydo-drive's thread\"}\n  keep thread id\n  write POST /api/v1/statuses {\"status\":\"{v}\",\"in_reply_to_id\":\"{thread}\"}\n  sid json id\n  read /api/v1/statuses/{sid}\n  aggregate /api/v1/statuses/{thread} replies_count\n  children /api/v1/statuses/{thread}/context descendants\n"), "{}", g.plan);
        assert_eq!(g.plan.matches("\nresource ").count(), 1, "{}", g.plan);
        let signup = &g
            .files
            .iter()
            .find(|(p, _)| p == "workload/first_drive_0_mastodon")
            .unwrap()
            .1;
        assert!(
            signup.contains(
                "exec hydo-oci web /.hydo/busybox chpst -u mastodon bundle exec rails runner '\n"
            ),
            "{signup}"
        );
        assert!(
            signup.contains("email: \"hydo_drive@mastodon.test\""),
            "{signup}"
        );
        assert!(
            signup.contains("t.update_column(:token, \"hydo-drive-0123456789abcdef\")"),
            "{signup}"
        );
        // the Ruby holds no single quote, which would end the shell's argument
        let ruby = signup.split("rails runner '").nth(1).unwrap();
        assert_eq!(ruby.matches('\'').count(), 1, "{ruby}");
        assert!(
            g.said
                .iter()
                .any(|l| l
                    .starts_with("redis: no workload of its own: web keeps its own data there")),
            "{:?}",
            g.said
        );
        assert!(
            !g.files.iter().any(|(p, _)| p.contains("sql")),
            "{:?}",
            g.said
        );
        assert!(
            g.manifest
                .contains("hydo-drive ready http 10.89.0.13:3000 /health"),
            "{}",
            g.manifest
        );
        assert!(g.manifest.contains("    env:\n      ALTERNATE_DOMAINS: \"10.89.0.13\"   # hydo onboard --auto: Mastodon refuses"), "{}", g.manifest);
        assert_eq!(
            g.manifest.matches("ALTERNATE_DOMAINS").count(),
            1,
            "{}",
            g.manifest
        );
        let two = mastodon_host(
            "  - name: web\n    env:\n      ALTERNATE_DOMAINS: \"a.test\"\n",
            "web",
            "10.0.0.1",
        );
        assert!(two.is_none(), "the service's line must follow a newline");
        let two = mastodon_host(
            "x\n  - name: web\n    env:\n      ALTERNATE_DOMAINS: \"a.test\"\n",
            "web",
            "10.0.0.1",
        )
        .unwrap();
        assert!(
            two.contains("ALTERNATE_DOMAINS: \"10.0.0.1,a.test\""),
            "{two}"
        );
    }

    /// Milestone 432 (tentative number): a Strapi app's first collection type, through the
    /// admin's content manager, and its uploads, whose folder becomes a volume.
    #[test]
    fn strapi_content_types_and_uploads() {
        let top = std::env::temp_dir().join(format!("hydo-strapi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let ct = top.join("src/api/article/content-types/article");
        std::fs::create_dir_all(&ct).unwrap();
        std::fs::write(
            top.join("package.json"),
            "{\"dependencies\":{\"@strapi/strapi\":\"5.66.0\"}}",
        )
        .unwrap();
        std::fs::write(ct.join("schema.json"), "{\"kind\":\"collectionType\",\"info\":{\"singularName\":\"article\"},\"attributes\":{\"title\":{\"type\":\"string\",\"required\":true},\"code\":{\"type\":\"string\",\"unique\":true},\"rank\":{\"type\":\"integer\"},\"kind\":{\"type\":\"enumeration\",\"enum\":[\"news\",\"blog\"]},\"cover\":{\"type\":\"media\"}}}").unwrap();
        let m = "format: 1\nname: s\ndata:\n  size_mib: 1280   # the data disk\n  dirs: [vol/strapi-data]\n\nservices:\n  - name: strapi\n    image_ref: \"strapi-hydo:5.66.0\"\n    port: 1337\n    addr: 10.89.0.11\n    ready: \"nc -z -w 2 10.89.0.11 1337\"\n    env:\n      DATABASE_HOST: \"strapiDB\"\n    mounts:\n      - {src: /etc/hosts, dst: /etc/hosts}\n      - {src: /etc/hydo/compose/bind/0-uploads, dst: /opt/app/public/uploads}\n  - name: strapidb\n    image_ref: \"postgres:16-alpine\"\n    port: 5432\n    addr: 10.89.0.12\n    env:\n      POSTGRES_USER: \"strapi\"\n      POSTGRES_PASSWORD: \"strapi\"\n      POSTGRES_DB: \"strapi\"\n    mounts:\n      - {src: /data/vol/strapi-data, dst: /var/lib/postgresql/data, copy_up: true}\nworkload:\n  steps: 20\n";
        let g = generate(m, &top).unwrap();
        let _ = std::fs::remove_dir_all(&top);
        assert!(g.plan.contains("  write POST /content-manager/collection-types/api::article.article {\"title\":\"{v}\",\"code\":\"{v}\",\"kind\":\"news\"}\n  sid json data.documentId\n  read /content-manager/collection-types/api::article.article/{sid}\n"), "{}", g.plan);
        assert!(
            g.plan.contains("  setup POST /admin/register-admin "),
            "{}",
            g.plan
        );
        assert_eq!(g.plan.matches("register-admin").count(), 1, "{}", g.plan);
        assert!(g.plan.contains("  login POST /admin/login {\"email\":\"hydo-drive@example.com\",\"password\":\"Hydo-drive-1\"}\n  token json data.token\n  write POST /upload multipart files=@{id}.txt\n  sid json 0.url\n  read {sid}\n  expect file\n"), "{}", g.plan);
        assert!(g.manifest.contains("      - {src: /data/vol/strapi-uploads, dst: /opt/app/public/uploads, copy_up: true}   # hydo onboard --auto"), "{}", g.manifest);
        assert!(
            g.manifest
                .contains("  dirs: [vol/strapi-data, vol/strapi-uploads]"),
            "{}",
            g.manifest
        );
        assert!(
            !g.manifest.contains("/etc/hydo/compose/bind/0-uploads, dst"),
            "{}",
            g.manifest
        );
        assert!(
            g.manifest
                .contains("hydo-drive ready http 10.89.0.11:1337 /_health"),
            "{}",
            g.manifest
        );
    }

    /// Milestone 432 (tentative number): a Rails controller's permitted parameters give the body.
    #[test]
    fn a_rails_body_from_permitted_parameters() {
        assert_eq!(
            rails_body("def status_params\n    params.permit(\n      :status,\n      :in_reply_to_id,\n      :spoiler_text,\n      media_ids: [],\n      poll: [\n        :multiple,\n        options: [],\n      ]\n    )\n  end").unwrap(),
            "{\"status\":\"{v}\"}"
        );
        assert_eq!(
            rails_body("params.require(:post).permit(:title, :body, :author_id, tags: [])")
                .unwrap(),
            "{\"post\":{\"title\":\"{v}\",\"body\":\"{v}\"}}"
        );
        assert!(rails_body("def create; end").is_none());
    }

    #[test]
    fn redis_with_its_default_aof_sync() {
        let s = Svc {
            name: "r".into(),
            image: "redis:7.4".into(),
            cmd: ["redis-server", "--appendonly", "yes"]
                .iter()
                .map(|x| x.to_string())
                .collect(),
            ..Default::default()
        };
        let r = redis_of(&s).unwrap();
        assert_eq!((r.1, r.4.as_deref()), ("reply", Some(REDIS_EVERYSEC)));
        let s = Svc {
            cmd: vec!["redis-server".into()],
            ..s
        };
        assert_eq!(redis_of(&s).unwrap().4, None);
        // Milestone 499 (tentative number): a store that asks for a password keeps the import's
        // readiness check and gets no workload (hydo-drive sends no AUTH)
        let s = Svc {
            cmd: vec![
                "/bin/sh".into(),
                "-c".into(),
                "redis-server --requirepass \"${REDIS_PASSWORD}\"".into(),
            ],
            ..s
        };
        assert!(redis_with_password(&s) && redis_of(&s).is_none());
    }

    #[test]
    fn openapi_counts_and_children() {
        let spec: Value = serde_json::from_str(r##"{"openapi":"3.0.0",
          "paths":{"/boards":{"post":{"requestBody":{"content":{"application/json":{"schema":{"properties":{"name":{"type":"string"}}}}}},
                      "responses":{"201":{"content":{"application/json":{"schema":{"properties":{"id":{"type":"string"}}}}}}}},
                     "get":{"responses":{"200":{"content":{"application/json":{"schema":{"properties":{"total":{"type":"integer"},"items":{"type":"array"}}}}}}}}},
                   "/boards/{boardId}":{"get":{"responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Board"}}}}}},
                     "patch":{"requestBody":{"content":{"application/json":{"schema":{"properties":{"name":{"type":"string"},"n":{"type":"integer"}}}}}}}},
                   "/boards/{boardId}/cards":{"post":{"requestBody":{"content":{"application/json":{"schema":{"properties":{"title":{"type":"string"}}}}}},
                      "responses":{"201":{"content":{"application/json":{"schema":{"properties":{"id":{"type":"string"}}}}}}}},
                     "get":{"responses":{"200":{"content":{"application/json":{"schema":{"type":"array","items":{}}}}}}}},
                   "/boards/{boardId}/cards/{cardId}":{"get":{}}},
          "components":{"schemas":{"Board":{"type":"object","properties":{"id":{"type":"string"},"card_count":{"type":"integer"}}}}}}"##).unwrap();
        let (l, why) = from_openapi(&spec).unwrap();
        assert_eq!(
            l,
            vec![
                "  setup POST /boards {\"name\":\"{v}\"}",
                "  keep parent id",
                "  write POST /boards/{parent}/cards {\"title\":\"{v}\"}",
                "  sid json id",
                "  read /boards/{parent}/cards/{sid}",
                "  list /boards/{parent}/cards",
                "  patch PATCH /boards/{parent} {\"name\":\"{v}\"}",
                "  aggregate /boards/{parent} card_count",
                "  children /boards/{parent}/cards .",
            ],
            "{why}"
        );
        // without a count of children: the collection with its list and the list's count
        let mut plain = spec.clone();
        plain["components"]["schemas"]["Board"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("card_count");
        let (l, _) = from_openapi(&plain).unwrap();
        assert_eq!(&l[3..], ["  list /boards", "  count total"]);
    }

    #[test]
    fn only_a_database() {
        let t = "format: 1\nname: x\nservices:\n  - name: db\n    image_ref: postgres:16\n    port: 5432\n    env:\n      POSTGRES_PASSWORD: \"a b\"\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        assert!(g.needs.is_none());
        assert!(
            !g.manifest.contains("hydo-drive readback"),
            "{}",
            g.manifest
        );
        assert!(!g.files.iter().any(|(p, _)| p.contains("_drive_")));
        assert!(g
            .files
            .iter()
            .any(|(_, t)| t.contains("postgres://postgres:a%20b@127.0.0.1:5432/postgres")));
    }

    /// Milestone 523 (tentative number): the rewritten manifest no longer tells a person to
    /// replace the placeholders, and a plan without a resource says that no workload writes
    /// through the application's API.
    #[test]
    fn the_header_and_description_say_what_auto_wrote() {
        let t = "# Generated by hydo compose from ../docker-compose.yml.\n# A STARTING POINT: the services, images, readiness checks and volumes come from the Compose\n# file; the workload and the invariant below are placeholders (search for TODO). `hydo guide\n# services` and MANIFEST.md, \"From Docker Compose\", explain every mapping.\n#\n# 1. sh fetch-images.sh           # fetch the images by digest (needs network, once)\n# 2. delete workload.run and the TODO invariant below (keep workload.steps and\n#    workload.timeout), and write the test as commands in hydo/workload/ and hydo/checks/\n#    (or a test: section): hydo guide workflow\n# 3. hydo build hydo.yaml\n#\n# Notes:\n# - version: 3 ignored\nformat: 1\nname: x\ndescription: \"imported from docker-compose.yml (1 services); TODO: what is tested\"\nservices:\n  - name: db\n    image_ref: postgres:16\n    port: 5432\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        let m = &g.manifest;
        assert!(
            !m.contains("are placeholders") && !m.contains("TODO"),
            "{m}"
        );
        assert!(m.contains("# Generated by hydo compose from ../docker-compose.yml.\n#\n# Notes:\n# - version: 3 ignored\n"), "{m}");
        assert!(
            m.contains("no workload writes through the application's own API yet"),
            "{m}"
        );
        assert!(!m.contains("every acknowledged write of hydo-drive"), "{m}");
        let web = t.replace(
            "  - name: db\n    image_ref: postgres:16\n    port: 5432\n",
            "  - name: kv\n    image_ref: redis:8\n    port: 6379\n",
        );
        let g = generate(&web, Path::new("/nonexistent")).unwrap();
        assert!(
            g.manifest
                .contains("every acknowledged write of hydo-drive is read back"),
            "{}",
            g.manifest
        );
    }

    /// Milestone 437 (tentative number): Vaultwarden through the Bitwarden API, with a form
    /// sign-in, and a plan that hydo-drive reads.
    #[test]
    fn vaultwarden_through_the_bitwarden_api() {
        let t = "format: 1\nname: vw\nservices:\n  - name: vaultwarden\n    image_ref: \"vaultwarden/server:latest\"\n    port: 80\n    addr: 10.89.0.11\n    ready: \"nc -z -w 2 10.89.0.11 80\"\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        assert!(g.needs.is_none());
        for want in [
            "resource r0 http 10.89.0.11:80\n  service vaultwarden\n  header Bitwarden-Client-Version: 2026.11.0\n",
            "  keep tok .\n",
            "\"emailVerificationToken\":\"{tok}\"",
            "  login POST /identity/connect/token form grant_type=password&username=hydo-drive%40example.com&",
            "  setup GET /api/accounts/profile\n  keep uid id\n",
            "\"name\":\"2.aHlkbw==|{v}|bWFj\"",
            "\"encryptedFor\":\"{uid}\"",
        ] {
            assert!(g.plan.contains(want), "{want}\n{}", g.plan);
        }
        assert!(
            g.manifest
                .contains("hydo-drive ready http 10.89.0.11:80 /alive"),
            "{}",
            g.manifest
        );
    }

    /// Milestone 445 (tentative number): Listmonk signs in with its login form as the
    /// administrator that its environment creates, which `--auto` fills in where the Compose
    /// file left it empty; its PostgreSQL is driven through it.
    #[test]
    fn listmonk_through_its_api() {
        let m = "format: 1\nname: lm\nservices:\n  - name: db\n    image_ref: \"postgres:17-alpine\"\n    port: 5432\n    addr: 10.89.0.11\n    env:\n      POSTGRES_USER: \"listmonk\"\n      POSTGRES_PASSWORD: \"listmonk\"\n      POSTGRES_DB: \"listmonk\"\n  - name: app\n    image_ref: \"listmonk/listmonk:latest\"\n    port: 9000\n    addr: 10.89.0.12\n    ready: \"nc -z -w 2 10.89.0.12 9000\"\n    env:\n      LISTMONK_db__host: \"db\"\n      LISTMONK_ADMIN_USER: \"\"\n      LISTMONK_ADMIN_PASSWORD: \"\"\n      TZ: \"Etc/UTC\"\nworkload:\n  steps: 20\n";
        let g = generate(m, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("resource r0 http 10.89.0.12:9000\n  service app\n  login POST /admin/login form username=hydodrive&password=hydo-drive-pass-1&next=%2Fadmin\n  token cookie session\n  write POST /api/subscribers {\"email\":\"{id}@example.com\",\"name\":\"{v}\",\"status\":\"enabled\"}\n  sid json data.id\n  read /api/subscribers/{sid}\n"), "{}", g.plan);
        assert_eq!(g.plan.matches("\nresource ").count(), 1, "{}", g.plan);
        assert!(
            !g.files.iter().any(|f| f.0.contains("sql")),
            "{:?}",
            g.files
        );
        for k in [
            "LISTMONK_ADMIN_USER: \"hydodrive\"   # hydo onboard --auto",
            "LISTMONK_ADMIN_PASSWORD: \"hydo-drive-pass-1\"   # hydo onboard --auto",
        ] {
            assert!(g.manifest.contains(k), "{k}\n{}", g.manifest);
        }
        assert!(
            !g.manifest.contains("LISTMONK_ADMIN_USER: \"\""),
            "{}",
            g.manifest
        );
        assert!(
            g.manifest.contains("      TZ: \"Etc/UTC\"\n"),
            "{}",
            g.manifest
        );
        assert!(
            g.manifest
                .contains("hydo-drive ready http 10.89.0.12:9000 /health"),
            "{}",
            g.manifest
        );
    }

    /// Milestone 445 (tentative number): ntfy's messages, with its documented loss at a restart
    /// when it has no cache file (a known finding), and the guest's addresses exempt from its
    /// request limit; with a cache file the loss is not documented.
    #[test]
    fn ntfy_with_its_documented_loss() {
        let m = "format: 1\nname: nt\nservices:\n  - name: ntfy\n    image_ref: \"binwiederhier/ntfy\"\n    cmd: [serve]\n    port: 80\n    addr: 10.89.0.11\n    ready: \"nc -z -w 2 10.89.0.11 80\"\n    env:\n      TZ: \"UTC\"\nworkload:\n  steps: 20\n";
        let g = generate(m, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("resource r0 http 10.89.0.11:80\n  service ntfy\n  write PUT /hydo-{id} {v}\n  sid client\n  read /hydo-{id}/json?poll=1&since=all\n  documented kill,stop,restart,cut,power-loss ntfy keeps its messages in memory"), "{}", g.plan);
        assert!(
            g.files.iter().any(|f| f.0 == "known-findings.yaml"),
            "{:?}",
            g.files
        );
        assert!(g.manifest.contains("faults_file: true"), "{}", g.manifest);
        assert!(
            g.manifest.contains(
                "      NTFY_VISITOR_REQUEST_LIMIT_EXEMPT_HOSTS: \"10.0.0.0/8,127.0.0.0/8\""
            ),
            "{}",
            g.manifest
        );
        let cached = m.replace(
            "      TZ: \"UTC\"\n",
            "      TZ: \"UTC\"\n      NTFY_CACHE_FILE: \"/var/cache/ntfy/cache.db\"\n",
        );
        let g = generate(&cached, Path::new("/nonexistent")).unwrap();
        assert!(!g.plan.contains("documented"), "{}", g.plan);
        assert!(!g.files.iter().any(|f| f.0 == "known-findings.yaml"));
    }

    /// Milestone 445 (tentative number): Mealie as its default administrator, Linkding with a
    /// token that a first command makes in its image, and Windmill's server (not its workers) as
    /// its first superadmin.
    #[test]
    fn mealie_linkding_and_windmill_through_their_apis() {
        let m = "format: 1\nname: ml\nservices:\n  - name: mealie\n    image_ref: \"ghcr.io/mealie-recipes/mealie:v3.33.0\"\n    port: 9000\n    addr: 10.89.0.11\nworkload:\n  steps: 20\n";
        let g = generate(m, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("  login POST /api/auth/token form username=changeme%40example.com&password=MyPassword\n  token json access_token\n  write POST /api/recipes {\"name\":\"{v}\"}\n  sid json .\n  read /api/recipes/{sid}\n"), "{}", g.plan);
        let l = "format: 1\nname: ld\nservices:\n  - name: linkding\n    image_ref: \"sissbruecker/linkding:latest\"\n    port: 9090\n    addr: 10.89.0.11\nworkload:\n  steps: 20\n";
        let g = generate(l, Path::new("/nonexistent")).unwrap();
        assert!(g.plan.contains("  header Authorization: Bearer hydodrive0123456789abcdef0123456789abcde\n  write POST /api/bookmarks/ "), "{}", g.plan);
        let first = g
            .files
            .iter()
            .find(|f| f.0 == "workload/first_drive_0_linkding")
            .expect("the token's command");
        assert!(
            first
                .1
                .contains("exec hydo-oci linkding python manage.py shell -c '"),
            "{}",
            first.1
        );
        assert!(
            first
                .1
                .contains("key=\"hydodrive0123456789abcdef0123456789abcde\""),
            "{}",
            first.1
        );
        assert!(LINKDING_TOKEN.len() <= 40);
        let w = "format: 1\nname: wm\nservices:\n  - name: db\n    image_ref: \"postgres:18\"\n    port: 5432\n    addr: 10.89.0.11\n    env:\n      POSTGRES_PASSWORD: \"changeme\"\n  - name: windmill_server\n    image_ref: \"ghcr.io/windmill-labs/windmill:main\"\n    port: 8000\n    addr: 10.89.0.12\n    env:\n      DATABASE_URL: \"postgres://postgres:changeme@db/windmill\"\n      MODE: \"server\"\n  - name: windmill_worker\n    image_ref: \"ghcr.io/windmill-labs/windmill:main\"\n    port: 8000\n    addr: 10.89.0.13\n    env:\n      DATABASE_URL: \"postgres://postgres:changeme@db/windmill\"\n      MODE: \"worker\"\nworkload:\n  steps: 20\n";
        let g = generate(w, Path::new("/nonexistent")).unwrap();
        assert!(
            g.said
                .iter()
                .any(|l| l.starts_with("windmill_worker: no resource (")),
            "{:?}",
            g.said
        );
        assert!(g.plan.contains("resource r0 http 10.89.0.12:8000\n  service windmill_server\n  login POST /api/auth/login {\"email\":\"admin@windmill.dev\",\"password\":\"changeme\"}\n  token json .\n"), "{}", g.plan);
        assert_eq!(g.plan.matches("\nresource ").count(), 1, "{}", g.plan);
    }

    /// Milestone 445 (tentative number): the build's warning about a folder that holds the
    /// program's own tree makes the service `writable: overlay`, without its tmpfs on the home;
    /// another folder still gets a tmpfs.
    #[test]
    fn a_folder_of_the_programs_tree_gets_the_overlay() {
        let m = "format: 1\nname: ff\nservices:\n  - name: app\n    image: {x86_64: images/a.tar}\n    port: 8080\n    mounts:\n      - {tmpfs: true, dst: \"~\", copy_up: true}\n      - {src: /data/vol/up, dst: /var/www/html/storage/upload, copy_up: true}\n  - name: db\n    image: {x86_64: images/b.tar}\n";
        let check = "hydo-build: warning: services: app: its image's build gives /var/www to the user www-data that it runs as, so its programs likely write there, but ... or `writable: true`. /var/www holds the image's working directory /var/www/html, the program's own tree: a tmpfs there would copy it\nhydo-build: warning: services: db: its image's build gives /run/mysqld to the user mysql that it runs as, so ...\n";
        let (t, said) = add_owned_mounts(m, check).unwrap();
        assert!(
            t.contains("\n  - name: app\n    writable: overlay   # hydo onboard --auto: "),
            "{t}"
        );
        assert!(!t.contains("dst: \"~\""), "{t}");
        assert!(t.contains("dst: /var/www/html/storage/upload"), "{t}");
        assert!(!t.contains("dst: /var/www,"), "{t}");
        assert!(
            t.contains("      - {tmpfs: true, dst: /run/mysqld, copy_up: true}"),
            "{t}"
        );
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(
            said[0].starts_with("app: writable: overlay, because /var/www holds"),
            "{said:?}"
        );
        assert!(add_overlay(&t, "app", "x").is_none());
    }

    /// Milestone 445 (tentative number): Grafana's documented default sign-in goes with its
    /// plan's lines; another image gets none.
    #[test]
    fn grafana_signs_in_with_its_default_admin() {
        let g = Svc {
            name: "grafana".into(),
            image: "grafana/grafana:13.4.0".into(),
            cmd: vec![],
            env: vec![],
            addr: None,
            port: Some(3000),
            job: false,
        };
        assert_eq!(
            default_signin(&g).unwrap(),
            "  header Authorization: Basic YWRtaW46YWRtaW4="
        );
        let mut h = g.clone();
        h.env
            .push(("GF_SECURITY_ADMIN_PASSWORD".into(), "pw".into()));
        assert_eq!(
            default_signin(&h).unwrap(),
            "  header Authorization: Basic YWRtaW46cHc="
        );
        h.image = "gitea/gitea:1".into();
        assert!(default_signin(&h).is_none());
    }

    /// Milestone 445 (tentative number): the services that `--auto` names when the disk does not
    /// fit, in the shape of Windmill's: a language server that nothing waits for, a proxy, and
    /// workers that share the server's tree, which stay.
    #[test]
    fn disk_advice_names_the_services_to_leave_out() {
        let m = "format: 1\nname: wm\nservices:\n  - name: db\n    image: {x86_64: a}\n  - name: windmill_server\n    depends_on: [db]\n  - name: windmill_worker\n    depends_on: [db]\n  - name: windmill_extra\n    depends_on: [windmill_server]\n  - name: lsp\n  - name: caddy\n";
        let plan = "settle 60\nresource r0 http 10.89.0.12:8000\n  service windmill_server\n";
        let r = "hydo-build: the disk would be about 14913 MiB (1 MiB of partition table, the root partition of 12928 MiB (1.3 times its content of about 9943 MiB: db: 471 MiB; windmill_server and windmill_worker: one tree of 4133 MiB (root.share_images); lsp: 5142 MiB; caddy: 63 MiB, and hydo's own files of 83 MiB) and data.size_mib 1536), more than the 4096 MiB that the hvx engine maps: it refuses";
        assert_eq!(
            disk_advice(m, plan, r).unwrap(),
            "no other service waits for lsp (5142 MiB), caddy (63 MiB) and the plan does not drive them: if the test does not need them, delete their entries from hydo/hydo.yaml, then run `hydo onboard --auto` again (it keeps hydo/)"
        );
        assert!(disk_advice(m, "", "no sizes here").is_none());
    }

    /// Milestone 445 (tentative number): an OpenAPI description whose file is not named after
    /// OpenAPI is found by its top-level key; a JSON file that only mentions the word deeper is
    /// not.
    #[test]
    fn openapi_files_by_their_key() {
        let dir = std::env::temp_dir().join(format!("hydo-autogen-oapi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("packages/open-api")).unwrap();
        std::fs::write(
            dir.join("packages/open-api/karakeep-openapi-spec.json"),
            "{\n  \"openapi\": \"3.0.0\",\n  \"info\": {\"title\": \"x\"}\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("packages/open-api/other.json"),
            "{\n  \"name\": {\"openapi\": 1}\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("api.yaml"),
            "# the API\nopenapi: 3.1.0\ninfo:\n  title: x\n",
        )
        .unwrap();
        std::fs::write(dir.join("swagger.json"), "{}").unwrap();
        let f: Vec<String> = openapi_files(&dir)
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        assert_eq!(
            f,
            [
                "swagger.json",
                "api.yaml",
                "packages/open-api/karakeep-openapi-spec.json"
            ],
            "{f:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 437 (tentative number): a guessed write route beside a store that hydo-drive
    /// writes by its protocol is a comment, so that its refusal does not stop the run.
    #[test]
    fn a_guessed_route_beside_a_store_is_a_comment() {
        let dir = std::env::temp_dir().join(format!("hydo-autogen-guess-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("server")).unwrap();
        std::fs::write(
            dir.join("server/app.js"),
            "const express = require('express');\nconst app = express();\napp.post('/api/notes', notes.add);\n",
        )
        .unwrap();
        let t = "format: 1\nname: x\nservices:\n  - name: redis\n    image_ref: \"redis:8\"\n    port: 6379\n  - name: app\n    image_ref: \"example/app:1\"\n    port: 3000\n";
        let g = generate(t, &dir).unwrap();
        assert!(g.plan.contains("resource r0 redis"), "{}", g.plan);
        assert!(
            g.plan.contains(
                "# resource r1 http 127.0.0.1:3000\n#   service app\n#   write POST /api/notes "
            ),
            "{}",
            g.plan
        );
        assert!(!g.plan.contains("\nresource r1"), "{}", g.plan);
        assert!(
            g.said
                .iter()
                .any(|l| l.starts_with("app: no resource: the write route POST /api/notes")),
            "{:?}",
            g.said
        );
        // alone, the guess is the plan's resource, so that its trial write says what is wrong
        let alone = "format: 1\nname: x\nservices:\n  - name: app\n    image_ref: \"example/app:1\"\n    port: 3000\n";
        let g = generate(alone, &dir).unwrap();
        assert!(
            g.plan.contains("\nresource r0 http 127.0.0.1:3000\n"),
            "{}",
            g.plan
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 523 (tentative number): the plan's API goes to the service that serves it, not
    /// to a one-shot job of the same image that the import lists first (a migration that sleeps
    /// after its work), not to a service on a store's port, and first to a service whose image
    /// is named after the repository.
    #[test]
    fn the_api_goes_to_the_server_not_a_job() {
        let dir = std::env::temp_dir().join(format!("hydo-autogen-server-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("api")).unwrap();
        std::fs::write(
            dir.join("api/app.js"),
            "const express = require('express');\nconst app = express();\napp.post('/api/notes', notes.add);\n",
        )
        .unwrap();
        let job = "format: 1\nname: x\nservices:\n  - name: migrate\n    image_ref: \"example/app:1\"\n    port: 8000\n    job: true\n  - name: app\n    image_ref: \"example/app:1\"\n    port: 8000\n";
        let g = generate(job, &dir).unwrap();
        assert!(g.plan.contains("\n  service app\n"), "{}", g.plan);
        assert!(
            g.said
                .iter()
                .any(|l| l.starts_with("migrate: no resource (no known protocol")),
            "{:?}",
            g.said
        );
        // a database protocol on a plain image's port, before the app
        let store = "format: 1\nname: x\nservices:\n  - name: docdb\n    image_ref: \"debian:bookworm-slim\"\n    port: 27017\n  - name: web\n    image_ref: \"example/web:1\"\n    port: 8080\n";
        let g = generate(store, &dir).unwrap();
        assert!(g.plan.contains("\n  service web\n"), "{}", g.plan);
        // a job and a sidecar before the service of the repository's own image
        let named = dir.join("notesapp");
        std::fs::create_dir_all(named.join(".git")).unwrap();
        std::fs::create_dir_all(named.join("api")).unwrap();
        std::fs::copy(dir.join("api/app.js"), named.join("api/app.js")).unwrap();
        std::fs::write(
            named.join(".git/config"),
            "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://github.com/someone/notesapp.git\n",
        )
        .unwrap();
        assert_eq!(repo_names(&named), vec!["notesapp", "someone"]);
        let side = "format: 1\nname: x\nservices:\n  - name: authz\n    image_ref: \"example/authz:2\"\n    port: 50051\n  - name: notes\n    image_ref: \"ghcr.io/someone/notesapp:latest\"\n    port: 3000\n";
        let g = generate(side, &named).unwrap();
        assert!(g.plan.contains("\n  service notes\n"), "{}", g.plan);
        // without such a name, the first one in service order as before
        let g = generate(side, &dir).unwrap();
        assert!(g.plan.contains("\n  service authz\n"), "{}", g.plan);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 437 (tentative number): pgvector's image is PostgreSQL (Chatwoot's database).
    #[test]
    fn pgvector_is_postgresql() {
        let t = "format: 1\nname: x\nservices:\n  - name: postgres\n    image_ref: \"pgvector/pgvector:pg16\"\n    port: 5432\n    addr: 10.89.0.14\n    env:\n      POSTGRES_DB: \"chatwoot\"\n      POSTGRES_HOST_AUTH_METHOD: \"trust\"\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        assert!(g.needs.is_none());
        assert!(g
            .files
            .iter()
            .any(|(_, t)| t.contains("postgres://postgres@10.89.0.14:5432/chatwoot")));
    }

    #[test]
    fn a_synced_store_acknowledges_with_its_answer() {
        let s = Svc {
            name: "v".into(),
            image: "valkey/valkey:9.1.3-alpine".into(),
            cmd: [
                "valkey-server",
                "--appendonly",
                "yes",
                "--appendfsync",
                "always",
            ]
            .iter()
            .map(|x| x.to_string())
            .collect(),
            ..Default::default()
        };
        assert_eq!(redis_of(&s).unwrap().1, "reply");
        let s = Svc {
            cmd: vec![
                "valkey-server".into(),
                "--replicaof".into(),
                "v1".into(),
                "6379".into(),
            ],
            ..s
        };
        let r = redis_of(&s).unwrap();
        assert_eq!((r.1, r.2.as_deref()), ("save", Some("v1")));
    }

    #[test]
    fn openapi_collections() {
        let spec: Value = serde_json::from_str(r##"{"openapi":"3.0.0","servers":[{"url":"http://x/api"}],
          "paths":{"/notes":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/New"}}}},
                     "responses":{"201":{"content":{"application/json":{"schema":{"properties":{"id":{"type":"integer"}}}}}}}}},
                   "/notes/{noteId}":{"get":{}}},
          "components":{"schemas":{"New":{"type":"object","required":["text","n"],"properties":{"text":{"type":"string"},"n":{"type":"integer"},"x":{"type":"string"}}}}}}"##).unwrap();
        let (l, why) = from_openapi(&spec).unwrap();
        assert_eq!(l[0], "  write POST /api/notes {\"text\":\"{v}\",\"n\":1}");
        assert_eq!(l[1], "  sid json id");
        assert_eq!(l[2], "  read /api/notes/{sid}");
        assert!(why.contains("POST /notes"));
        let spec: Value =
            serde_json::from_str(r#"{"paths":{"/kv/{key}":{"put":{},"get":{}}}}"#).unwrap();
        assert_eq!(from_openapi(&spec).unwrap().0[0], "  write PUT /kv/{id} {}");
    }

    /// Milestone 495 (tentative number): a create's body from real descriptions. Vikunja 2.8.0's
    /// Swagger 2.0 label (no `required`, no `readOnly`) keeps the fields that a client sets: the
    /// times that it cannot change, the user who made it (a nested object), its numeric id and
    /// the 7 characters of `hex_color` are left out. Gotify 3.2.0's application keeps its
    /// required fields but the `readOnly` ones. A required nested object takes only its
    /// required fields, and a required time a time.
    #[test]
    fn create_bodies_leave_out_what_the_server_sets() {
        let vikunja: Value = serde_json::from_str(r##"{"swagger":"2.0","basePath":"/api/v1",
          "paths":{"/labels":{"put":{"parameters":[{"description":"The label object","name":"label","in":"body","required":true,"schema":{"$ref":"#/definitions/models.Label"}}],
                     "responses":{"201":{"description":"The created label object.","schema":{"$ref":"#/definitions/models.Label"}}}}},
                   "/labels/{id}":{"get":{"parameters":[{"type":"integer","description":"Label ID","name":"id","in":"path","required":true}]}}},
          "definitions":{
            "models.Label":{"type":"object","properties":{
              "created":{"description":"A timestamp when this label was created. You cannot change this value.","type":"string"},
              "created_by":{"description":"The user who created this label","allOf":[{"$ref":"#/definitions/user.User"}]},
              "description":{"description":"The label description.","type":"string"},
              "hex_color":{"description":"The color this label has in hex format.","type":"string","maxLength":7},
              "id":{"description":"The unique, numeric id of this label.","type":"integer"},
              "title":{"description":"The title of the label. You'll see this one on tasks associated with it.","type":"string","maxLength":250,"minLength":1},
              "updated":{"description":"A timestamp when this label was last updated. You cannot change this value.","type":"string"}}},
            "user.User":{"type":"object","properties":{
              "created":{"description":"A timestamp when this task was created. You cannot change this value.","type":"string"},
              "email":{"description":"The user's email address.","type":"string","maxLength":250},
              "id":{"description":"The unique, numeric id of this user.","type":"integer"},
              "name":{"description":"The full name of the user.","type":"string"},
              "username":{"description":"The username of the user. Is always unique.","type":"string","maxLength":250,"minLength":1}}}}}"##).unwrap();
        let spec = as_openapi3(vikunja);
        let (l, _) = from_openapi(&spec).unwrap();
        assert_eq!(
            l[0],
            r#"  write PUT /api/v1/labels {"description":"{v}","title":"{v}"}"#
        );
        // Gotify 3.2.0's application: required, with readOnly fields
        let gotify: Value = serde_json::from_str(r##"{"type":"object","required":["id","name","description","internal","image","createdAt","sortKey"],"properties":{
            "createdAt":{"description":"The date the application was created.","type":"string","format":"date-time","readOnly":true,"example":"2019-01-01T00:00:00Z"},
            "defaultPriority":{"type":"integer","format":"int64","example":4},
            "description":{"type":"string","example":"Backup server for the interwebs"},
            "id":{"type":"integer","format":"int64","readOnly":true,"example":5},
            "image":{"type":"string","readOnly":true,"example":"image/image.jpeg"},
            "internal":{"type":"boolean","readOnly":true,"example":false},
            "lastUsed":{"type":"string","format":"date-time","readOnly":true},
            "name":{"type":"string","example":"Backup Server"},
            "sortKey":{"type":"string","example":"a1"},
            "token":{"type":"string","readOnly":true}}}"##).unwrap();
        assert_eq!(
            body_for(&Value::Null, &gotify, 0).to_string(),
            r#"{"description":"{v}","name":"{v}","sortKey":"{v}"}"#
        );
        // a required nested object takes its required fields; a required time is a time; an
        // optional time, a UUID and another item stay out; a short required text its example
        let s: Value = serde_json::from_str(r##"{"components":{"schemas":{
            "Ref":{"type":"object","required":["id"],"properties":{"id":{"type":"integer"},"name":{"type":"string"}}}}},
          "x":{"type":"object","properties":{
            "title":{"type":"string"},
            "project":{"$ref":"#/components/schemas/Ref"},
            "owner":{"$ref":"#/components/schemas/Ref"},
            "due":{"type":"string","format":"date-time"},
            "start":{"type":"string","format":"date-time"},
            "uid":{"type":"string","format":"uuid"},
            "createdAt":{"type":"string"},
            "lastModified":{"type":"string"},
            "code":{"type":"string","maxLength":3,"example":"abc"},
            "note":{"type":"string","description":"Set by the server."},
            "done":{"type":"boolean"}},
            "required":["title","project","due","code"]}}"##).unwrap();
        assert_eq!(
            body_for(&s, &s["x"], 0).to_string(),
            r#"{"title":"{v}","project":{"id":1},"due":"2026-01-01T00:00:00Z","code":"abc"}"#
        );
        // without a list of required fields: the fields that a client sets. Milestone 496
        // (tentative number): an optional flag, list or another item's id stays the server's
        let mut y = s["x"].clone();
        y.as_object_mut().unwrap().remove("required");
        y["properties"]["id"] = serde_json::json!({"type": "integer"});
        y["properties"]["parent_project_id"] = serde_json::json!({"type": "integer"});
        y["properties"]["views"] = serde_json::json!({"type": "array"});
        assert_eq!(body_for(&s, &y, 0).to_string(), r#"{"title":"{v}"}"#);
        for (k, t) in [
            ("created", true),
            ("updated_at", true),
            ("createdAt", true),
            ("creation_date", true),
            ("last_modified", true),
            ("date_created", true),
            ("update_time", true),
            ("title", false),
            ("creator", false),
            ("updates", false),
            ("create", false),
        ] {
            let n: String = k
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase();
            assert_eq!(server_time(&n), t, "{k}");
        }
    }

    #[test]
    fn nothing_to_drive() {
        let t = "format: 1\nname: x\nservices:\n  - name: cache\n    image_ref: memcached:1.6\n    port: 5432\n";
        let g = generate(t, Path::new("/nonexistent")).unwrap();
        assert!(g
            .needs
            .as_deref()
            .unwrap()
            .contains("no service has an API"));
        assert!(
            !plan_has_resource(&g.plan) && g.plan.contains("# resource r0 http 127.0.0.1:5432")
        );
        assert!(g.manifest.contains("final: hydo-drive readback"));
    }

    fn svc(name: &str, env: &[(&str, &str)]) -> Svc {
        Svc {
            name: name.into(),
            image: format!("example/{name}:1"),
            cmd: vec![],
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            addr: None,
            port: Some(2342),
            job: false,
        }
    }

    /// Milestone 479 (tentative number): the account that a Compose file names for an app, not
    /// a database's or a mail server's.
    #[test]
    fn a_named_administrator_is_found() {
        let p = svc(
            "photoprism",
            &[
                ("PHOTOPRISM_DATABASE_PASSWORD", "dbpw"),
                ("PHOTOPRISM_ADMIN_USER", "admin"),
                ("PHOTOPRISM_ADMIN_PASSWORD", "insecure"),
            ],
        );
        assert_eq!(
            named_signin(&p),
            Some((
                "admin".into(),
                "insecure".into(),
                "PHOTOPRISM_ADMIN_USER and PHOTOPRISM_ADMIN_PASSWORD".into()
            ))
        );
        let g = svc("gotify", &[("GOTIFY_DEFAULTUSER_PASS", "admin")]);
        assert_eq!(named_signin(&g).unwrap().0, "admin");
        let d = svc(
            "app",
            &[
                ("DB_PASSWORD", "x"),
                ("SMTP_PASSWORD", "y"),
                ("POSTGRES_PASSWORD", "z"),
                ("APP_ADMIN_PASSWORD", ""),
            ],
        );
        assert_eq!(named_signin(&d), None);
        let pair = svc("app", &[("KIMAI_USERNAME", "u"), ("KIMAI_PASSWORD", "p")]);
        assert_eq!(named_signin(&pair).unwrap().0, "u");
    }

    /// Milestone 552 (tentative number): the kind of authentication and the credentials that a
    /// Compose environment sets for the app's own API.
    #[test]
    fn the_compose_environment_names_the_apps_authentication() {
        let dagu = svc(
            "dagu",
            &[
                ("DAGU_HOST", "0.0.0.0"),
                ("DAGU_AUTH_MODE", "basic"),
                ("DAGU_AUTH_BASIC_USERNAME", "hydo"),
                ("DAGU_AUTH_BASIC_PASSWORD", "hydo-dagu-pass"),
            ],
        );
        let basic = EnvAuth::Basic {
            user: "hydo".into(),
            pw: "hydo-dagu-pass".into(),
            names: "DAGU_AUTH_BASIC_USERNAME and DAGU_AUTH_BASIC_PASSWORD".into(),
        };
        assert_eq!(env_auth(&dagu), Some(basic.clone()));
        // the variables say BASIC without a mode
        let mut no_mode = dagu.clone();
        no_mode.env.retain(|(k, _)| k != "DAGU_AUTH_MODE");
        assert_eq!(env_auth(&no_mode), Some(basic.clone()));
        // a mode of basic with an administrator's pair
        let admin = svc(
            "app",
            &[
                ("APP_AUTH_TYPE", "Basic"),
                ("APP_ADMIN_USER", "root"),
                ("APP_ADMIN_PASSWORD", "pw"),
            ],
        );
        assert!(
            matches!(env_auth(&admin), Some(EnvAuth::Basic { user, .. }) if user == "root"),
            "{:?}",
            env_auth(&admin)
        );
        // another mode (a built-in sign-in) leaves the sign-in to the description
        let builtin = svc(
            "dagu",
            &[
                ("DAGU_AUTH_MODE", "builtin"),
                ("DAGU_AUTH_BASIC_USERNAME", "hydo"),
                ("DAGU_AUTH_BASIC_PASSWORD", "x"),
                ("DAGU_AUTH_TOKEN", "t0k"),
            ],
        );
        assert_eq!(env_auth(&builtin), None);
        // the app's own token, by the mode and without it
        let token = svc(
            "dagu",
            &[("DAGU_AUTH_MODE", "token"), ("DAGU_AUTH_TOKEN", "t0k")],
        );
        let t = EnvAuth::Token {
            value: "t0k".into(),
            name: "DAGU_AUTH_TOKEN".into(),
        };
        assert_eq!(env_auth(&token), Some(t.clone()));
        let key = svc("app", &[("APP_API_KEY", "k3y")]);
        assert!(
            matches!(env_auth(&key), Some(EnvAuth::Token { name, .. }) if name == "APP_API_KEY")
        );
        // another program's token, a database's password, a placeholder: nothing
        for env in [
            vec![("GITHUB_API_TOKEN", "x"), ("OPENAI_API_KEY", "y")],
            vec![("SENTRY_AUTH_TOKEN", "x"), ("REDIS_AUTH_TOKEN", "y")],
            vec![("APP_JWT_SECRET", "x"), ("TELEGRAM_BOT_TOKEN", "y")],
            vec![("APP_API_KEY", "${APP_API_KEY}")],
            vec![("DB_BASIC_PASSWORD", "")],
        ] {
            assert_eq!(env_auth(&svc("app", &env)), None, "{env:?}");
        }
        // the plan's lines: basic authentication is sure; a token takes the description's
        // header of an API key, else it is a bearer token
        let (line, how, sure) = env_auth_lines(&basic, None);
        assert_eq!(
            line,
            "  header Authorization: Basic aHlkbzpoeWRvLWRhZ3UtcGFzcw=="
        );
        assert!(sure && how.contains("DAGU_AUTH_BASIC_USERNAME"), "{how}");
        let keyed = serde_json::json!({"components": {"securitySchemes": {"k": {"type": "apiKey", "in": "header", "name": "X-Api-Key"}}}});
        let (line, _, sure) = env_auth_lines(&t, Some(&keyed));
        assert_eq!(line, "  header X-Api-Key: t0k");
        assert!(sure);
        let bearer = serde_json::json!({"components": {"securitySchemes": {"b": {"type": "http", "scheme": "bearer"}}}});
        let (line, _, sure) = env_auth_lines(&t, Some(&bearer));
        assert_eq!(line, "  header Authorization: Bearer t0k");
        assert!(sure);
        assert!(!env_auth_lines(&t, None).2);
    }

    /// Milestone 552 (tentative number): Dagu's case. The description has a sign-in route and
    /// declares basic authentication, and the Compose file sets basic authentication: the plan
    /// sends the Compose file's user by basic authentication, not through the route.
    #[test]
    fn the_compose_files_basic_authentication_before_the_descriptions_sign_in() {
        let top = std::env::temp_dir().join(format!("hydo-envauth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(top.join("api/v1")).unwrap();
        std::fs::write(top.join("api/v1/openapi.yaml"), DAGU_LIKE).unwrap();
        let m = "format: 1\nname: d\nservices:\n  - name: dagu\n    image_ref: \"example/dagu:2\"\n    port: 8080\n    addr: 10.89.0.11\n    env:\n      DAGU_AUTH_MODE: \"basic\"\n      DAGU_AUTH_BASIC_USERNAME: \"hydo\"\n      DAGU_AUTH_BASIC_PASSWORD: \"hydo-dagu-pass\"\n    mounts:\n      - {src: /etc/hosts, dst: /etc/hosts}\nworkload:\n  steps: 20\n";
        let g = generate(m, &top).unwrap();
        assert!(
            g.plan.contains("resource r0 http 10.89.0.11:8080\n  service dagu\n  header Authorization: Basic aHlkbzpoeWRvLWRhZ3UtcGFzcw==\n  write POST /api/v1/dags {\"name\":\"{v}\"}\n  sid json name\n  read /api/v1/dags/{sid}\n"),
            "{}",
            g.plan
        );
        assert!(!g.plan.contains("login POST"), "{}", g.plan);
        assert!(
            g.said.iter().any(|l| l.contains("signed in by basic authentication as the user that the Compose file sets (DAGU_AUTH_BASIC_USERNAME and DAGU_AUTH_BASIC_PASSWORD)")),
            "{:?}",
            g.said
        );
        // without the Compose file's credentials the description's sign-in stays
        let plain = m
            .replace("      DAGU_AUTH_MODE: \"basic\"\n", "")
            .replace("_BASIC", "_ADMIN");
        let g = generate(&plain, &top).unwrap();
        assert!(
            g.plan.contains("  login POST /api/v1/auth/login {"),
            "{}",
            g.plan
        );
        // the app answers that its sign-in route is off: the resource signs in by basic
        // authentication with the named account, once; an answer that says nothing of it
        // changes nothing
        let why = "the write failed: login POST /api/v1/auth/login answered 401: {\"code\":\"unauthorized\",\"message\":\"Authentication is not enabled\"}";
        let (p, what) = switch_signin(&g.plan, "r0", why, &plain, &top).unwrap();
        assert!(
            p.contains("resource r0 http 10.89.0.11:8080\n  service dagu\n  header Authorization: Basic aHlkbzpoeWRvLWRhZ3UtcGFzcw==\n  write POST /api/v1/dags "),
            "{p}"
        );
        assert!(
            !p.contains("login POST") && !p.contains("token json"),
            "{p}"
        );
        assert!(what.contains("sign-in route is off"), "{what}");
        let refused = "the write failed: login POST /api/v1/auth/login answered 401: {\"message\":\"invalid credentials\"}";
        assert!(switch_signin(&g.plan, "r0", refused, &plain, &top).is_none());
        // and the other way: the app answers that basic authentication is off, so the resource
        // signs in through the description's route
        let basic_plan = p;
        let why = "the write failed: POST /api/v1/dags answered 401: {\"message\":\"basic auth is disabled\"}";
        let (p, what) = switch_signin(&basic_plan, "r0", why, &plain, &top).unwrap();
        assert!(
            p.contains("  service dagu\n  login POST /api/v1/auth/login {\"username\":\"hydo\",\"password\":\"hydo-dagu-pass\"}\n  token json token\n  write POST /api/v1/dags "),
            "{p}"
        );
        assert!(!p.contains("Basic "), "{p}");
        assert!(
            what.contains("through the description's POST /api/v1/auth/login"),
            "{what}"
        );
        let _ = std::fs::remove_dir_all(&top);
        assert!(signin_off("x answered 403: Authentication is not enabled"));
        assert!(!signin_off("x answered 400: the feature is not enabled"));
        assert!(!signin_off("x answered 401: unauthorized"));
    }

    /// A description in Dagu's shape (Milestone 552): a sign-in route, basic authentication and
    /// a bearer token, and a collection of DAGs.
    const DAGU_LIKE: &str = "openapi: 3.0.0\nservers:\n  - url: /api/v1\npaths:\n  /auth/login:\n    post:\n      requestBody:\n        content:\n          application/json:\n            schema:\n              type: object\n              properties:\n                username: {type: string}\n                password: {type: string}\n      responses:\n        '200':\n          content:\n            application/json:\n              schema:\n                type: object\n                properties:\n                  token: {type: string}\n  /dags:\n    get:\n      responses:\n        '200': {description: ok}\n    post:\n      requestBody:\n        content:\n          application/json:\n            schema:\n              type: object\n              required: [name]\n              properties:\n                name: {type: string}\n      responses:\n        '201':\n          content:\n            application/json:\n              schema:\n                type: object\n                properties:\n                  name: {type: string}\n  /dags/{fileName}:\n    get:\n      parameters:\n        - {name: fileName, in: path, required: true, schema: {type: string}}\n      responses:\n        '200':\n          content:\n            application/json:\n              schema:\n                type: object\n                properties:\n                  name: {type: string}\ncomponents:\n  securitySchemes:\n    basicAuth: {type: http, scheme: basic}\n    apiToken: {type: http, scheme: bearer}\nsecurity:\n  - apiToken: []\n  - basicAuth: []\n  - {}\n";

    /// Milestone 479 (tentative number): a Swagger 2.0 description in OpenAPI 3's shape; a PUT
    /// beside the collection's POST is an update, so the POST makes the trial item; the
    /// description's sign-in operation signs in as the named administrator.
    #[test]
    fn a_swagger_description_with_its_sign_in() {
        let spec: Value = serde_json::from_str(r##"{"swagger":"2.0","basePath":"/",
          "securityDefinitions":{"BearerAuth":{"type":"apiKey","in":"header","name":"Authorization"}},
          "paths":{
            "/api/v1/albums":{"post":{"parameters":[{"in":"body","name":"album","schema":{"$ref":"#/definitions/form.Album"}}],
                "responses":{"200":{"schema":{"$ref":"#/definitions/entity.Album"}}}},
              "get":{"parameters":[{"in":"query","name":"count","required":true,"type":"integer","maximum":100000},{"in":"query","name":"q","type":"string"}]}},
            "/api/v1/albums/{uid}":{"get":{"responses":{"200":{"schema":{"$ref":"#/definitions/entity.Album"}}}},
                "put":{"parameters":[{"in":"body","name":"album","schema":{"$ref":"#/definitions/form.Album"}}]}},
            "/api/v1/session":{"post":{"parameters":[{"in":"body","name":"login","schema":{"$ref":"#/definitions/form.Login"}}],
                "responses":{"200":{"schema":{"$ref":"#/definitions/gin.H"}}}}},
            "/api/v1/oauth/token":{"post":{}},
            "/auth/local/login":{"post":{"consumes":["application/x-www-form-urlencoded"],"parameters":[{"in":"formData","name":"name","type":"string"}]}}},
          "definitions":{
            "form.Album":{"type":"object","properties":{"Title":{"type":"string"}}},
            "entity.Album":{"type":"object","properties":{"CoverUID":{"type":"string"},"ID":{"type":"integer"},"Title":{"type":"string"},"UID":{"type":"string"}}},
            "form.Login":{"type":"object","properties":{"code":{"type":"string"},"email":{"type":"string"},"password":{"type":"string"},"username":{"type":"string"}}},
            "gin.H":{"type":"object","additionalProperties":{}}}}"##).unwrap();
        let spec = as_openapi3(spec);
        let (l, why) = from_openapi(&spec).unwrap();
        assert_eq!(
            l[0], "  write POST /api/v1/albums {\"Title\":\"{v}\"}",
            "{why}"
        );
        assert_eq!(l[1], "  sid json UID");
        assert_eq!(l[2], "  read /api/v1/albums/{sid}");
        assert_eq!(l[3], "  list /api/v1/albums?count=1000");
        let (sign, how, sure) = signin_lines(Some(&spec), None, "admin", "insecure");
        assert_eq!(
            sign,
            vec![
                "  login POST /api/v1/session {\"username\":\"admin\",\"password\":\"insecure\"}",
                "  token json access_token",
            ]
        );
        assert!(sure && how.contains("POST /api/v1/session"), "{how}");
        // basic authentication that a description declares
        let basic: Value = serde_json::from_str(
            r#"{"swagger":"2.0","securityDefinitions":{"basicAuth":{"type":"basic"}},"paths":{}}"#,
        )
        .unwrap();
        let (sign, _, sure) = signin_lines(Some(&as_openapi3(basic)), None, "admin", "admin");
        assert_eq!(sign, vec!["  header Authorization: Basic YWRtaW46YWRtaW4="]);
        assert!(sure);
        // nothing that says how: a guess
        let (_, how, sure) = signin_lines(None, None, "admin", "admin");
        assert!(!sure && how.contains("guess"), "{how}");
    }

    /// Milestone 550 (tentative number): a description whose own `security` asks for a bearer
    /// token, and whose token operation alone takes basic authentication (SFTPGo's `GET
    /// /api/v2/token`): the plan signs in there by basic authentication and sends the token
    /// after it, never basic authentication with the writes.
    #[test]
    fn basic_authentication_for_a_token_then_the_token() {
        let spec: Value = serde_json::from_str(
            r##"{"openapi":"3.0.3","servers":[{"url":"/api/v2"}],
            "security":[{"BearerAuth":[]},{"APIKeyAuth":[]}],
            "paths":{
              "/healthz":{"get":{"security":[],"responses":{"200":{"description":"ok"}}}},
              "/shares/{id}":{"get":{"security":[{"BasicAuth":[]}],"responses":{"200":{"description":"zip"}}}},
              "/token":{"get":{"security":[{"BasicAuth":[]}],
                "parameters":[{"in":"header","name":"X-OTP","required":false,"schema":{"type":"string"}}],
                "responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Token"}}}}}}},
              "/user/token":{"get":{"security":[{"BasicAuth":[]}],
                "responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Token"}}}}}}},
              "/folders":{"post":{"responses":{"201":{"description":"made"}}}}},
            "components":{"schemas":{"Token":{"type":"object","properties":{"access_token":{"type":"string"},"expires_at":{"type":"string"}}}},
              "securitySchemes":{"BasicAuth":{"type":"http","scheme":"basic"},
                "BearerAuth":{"type":"http","scheme":"bearer"},
                "APIKeyAuth":{"type":"apiKey","in":"header","name":"X-API-KEY"}}}}"##,
        )
        .unwrap();
        assert!(!declares_basic(&spec));
        let (sign, how, sure) = signin_lines(Some(&spec), None, "admin", "pw");
        assert_eq!(
            sign,
            vec![
                "  header Authorization: Basic YWRtaW46cHc=",
                "  login GET /api/v2/token",
                "  token json access_token",
            ]
        );
        assert!(sure && how.contains("GET /api/v2/token"), "{how}");
        let plan = format!(
            "resource r0 http app:8080\n{}\n  write POST /api/v2/folders {{\"name\":\"{{v}}\"}}\n  read /api/v2/folders/{{v}}\n",
            sign.join("\n")
        );
        assert!(plan.contains("  login GET /api/v2/token\n  token json access_token\n"));
        // a description whose own security takes basic authentication keeps it for every request
        let mut every = spec.clone();
        every["security"] = serde_json::json!([{"BasicAuth": []}]);
        assert!(declares_basic(&every) && basic_token_op(&every).is_none());
        let (sign, _, _) = signin_lines(Some(&every), None, "admin", "pw");
        assert_eq!(sign, vec!["  header Authorization: Basic YWRtaW46cHc="]);
        // ... and so does one without its own security
        every.as_object_mut().unwrap().remove("security");
        assert!(declares_basic(&every));
    }

    /// Milestone 479 (tentative number): the trial write of the route scan says that it makes
    /// something, and is never a delete.
    #[test]
    fn the_trial_route_makes_and_does_not_delete() {
        let w = crate::writescan::scan_texts(&[(
            "src/attachment.controller.ts",
            "import { Controller, Post } from '@nestjs/common';\n@Controller()\nexport class C {\n  @Post('attachments/delete')\n  deleteAttachment() {}\n  @Post('attachments/info')\n  info() {}\n  @Post('auth/verify')\n  verify() {}\n  @Post('comments/update')\n  update(@AuthUser() user: User) {}\n  @Post('pages/create')\n  createPage(@AuthUser() user: User) {}\n}\n",
        )]);
        let (l, why) = from_routes(Path::new("/nonexistent"), &w).unwrap();
        assert!(
            l[0].starts_with("  write POST /pages/create "),
            "{l:?} {why}"
        );
    }

    fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hydo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (p, t) in files {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        d
    }

    /// Milestone 493 (tentative number): a NestJS app whose first user its setup route makes,
    /// and whose reads are POSTs: the plan makes the user, signs in with the body of the sign-in's
    /// class, and writes a collection's item with the body of its class, read back by a POST.
    #[test]
    fn a_first_user_that_a_setup_route_makes() {
        let d = tree(
            "first-user-nest",
            &[
                (
                    "src/main.ts",
                    "import { NestFactory } from '@nestjs/core';\nasync function bootstrap() {\n  const app = await NestFactory.create(AppModule);\n  app.setGlobalPrefix('api');\n}\n",
                ),
                (
                    "src/auth/auth.controller.ts",
                    "import { Controller, Post, Body } from '@nestjs/common';\nimport { LoginDto } from './dto/login.dto';\nimport { CreateAdminUserDto } from './dto/create-admin-user.dto';\n@Controller('auth')\nexport class AuthController {\n  @Post('login')\n  async login(\n    @Res({ passthrough: true }) res: FastifyReply,\n    @Body() loginInput: LoginDto,\n  ) {}\n\n  @Post('setup')\n  async setupWorkspace(\n    @Body() dto: CreateAdminUserDto,\n  ) {}\n}\n",
                ),
                (
                    "src/auth/dto/login.dto.ts",
                    "export class LoginDto {\n  @IsNotEmpty()\n  @IsEmail()\n  email: string;\n\n  @IsNotEmpty()\n  @IsString()\n  password: string;\n}\n",
                ),
                (
                    "src/auth/dto/create-admin-user.dto.ts",
                    "export class CreateAdminUserDto {\n  @IsNotEmpty()\n  name: string;\n  @IsEmail()\n  email: string;\n  @MinLength(8)\n  password: string;\n  @IsOptional()\n  workspaceName?: string;\n}\n",
                ),
                (
                    "src/space/space.controller.ts",
                    "import { Controller, Post, Body } from '@nestjs/common';\nimport { CreateSpaceDto } from './dto/create-space.dto';\nimport { SpaceIdDto } from './dto/space-id.dto';\nimport { CreatePageDto } from './dto/create-page.dto';\n@Controller('spaces')\nexport class SpaceController {\n  @Post('delete')\n  deleteSpace(@Body() dto: SpaceIdDto) {}\n  @Post('info')\n  getSpaceInfo(\n    @Body() spaceIdDto: SpaceIdDto,\n    @AuthUser() user: User,\n  ) {}\n  @Post('create')\n  createSpace(\n    @Body() createSpaceDto: CreateSpaceDto,\n    @AuthUser() user: User,\n  ) {}\n  @Post('pages/create')\n  createPage(@Body() dto: CreatePageDto) {}\n}\n",
                ),
                (
                    "src/space/dto/create-space.dto.ts",
                    "export class CreateSpaceDto {\n  @MinLength(2)\n  @IsString()\n  name: string;\n\n  @IsOptional()\n  @IsString()\n  description?: string;\n\n  @Matches(/^[a-zA-Z0-9][a-zA-Z0-9_-]*$/, {\n    message: 'slug',\n  })\n  slug: string;\n}\n",
                ),
                (
                    "src/space/dto/space-id.dto.ts",
                    "export class SpaceIdDto {\n  @IsString()\n  @IsNotEmpty()\n  spaceId: string;\n}\n",
                ),
                (
                    "src/space/dto/create-page.dto.ts",
                    "export class CreatePageDto {\n  @IsOptional()\n  title?: string;\n  @IsUUID()\n  spaceId: string;\n}\n",
                ),
            ],
        );
        let w = crate::writescan::scan_writes(&d);
        let (lines, how, sure) = first_user_signin(&d, None, &w).unwrap();
        assert!(sure, "{how}");
        assert_eq!(
            lines[1..],
            [
                r#"  firstuser POST /api/auth/setup {"name":"hydodrive","email":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}"#,
                r#"  login POST /api/auth/login {"email":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}"#,
                "  token auto",
            ],
            "{how}"
        );
        assert!(
            how.contains("the first user that the route POST /api/auth/setup makes"),
            "{how}"
        );
        // the page's create names its space by id: the space's create is the trial write
        let (l, why) = from_routes(&d, &w).unwrap();
        assert_eq!(
            l,
            [
                r#"  write POST /api/spaces/create {"name":"{v}","description":"{v}","slug":"{v}"}"#,
                "  sid json id",
                r#"  read POST /api/spaces/info {"spaceId":"{sid}"}"#,
            ],
            "{why}"
        );
        // the whole plan: the app's write is a resource, not a comment
        let m = "services:\n  - name: app\n    image: example/app:1\n    addr: 10.89.0.11\n    port: 3000\n    env:\n      APP_SECRET: x\n";
        let g = generate(m, &d).unwrap();
        assert!(
            g.plan.contains("resource r0 http 10.89.0.11:3000"),
            "{}",
            g.plan
        );
        assert!(
            g.plan.contains("\n  firstuser POST /api/auth/setup "),
            "{}",
            g.plan
        );
        hydo_drive_parses(&g.plan);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 550 (tentative number): a Rust server's setup wizard (SilverBullet's `POST
    /// /.setup/api/complete`, whose body is a serde struct with `rename_all = "camelCase"`) makes
    /// the first user, and the OAuth client registration of its MCP server (`POST
    /// /.auth/register` in `mcp_oauth.rs`, a body with `redirect_uris`) is no sign-up.
    #[test]
    fn a_setup_wizard_of_a_rust_server_and_not_an_oauth_registration() {
        let d = tree(
            "first-user-rust-wizard",
            &[
                (
                    "server/src/handlers/mcp_oauth.rs",
                    "use axum::{routing::post, Json, Router};\npub fn router() -> Router {\n    Router::new()\n        .route(\"/.auth/mcp/token\", post(token).options(preflight))\n        .route(\"/.auth/register\", post(register).options(preflight))\n}\n#[derive(Deserialize)]\nstruct RegisterRequest {\n    redirect_uris: Vec<String>,\n    #[serde(default)]\n    client_name: Option<String>,\n}\nasync fn register(Json(req): Json<RegisterRequest>) -> Response {\n    todo!()\n}\n",
                ),
                (
                    "server/src/multi/setup_api.rs",
                    "use axum::{routing::{get, post}, Json, Router};\npub fn router(state: Arc<SetupState>) -> Router {\n    Router::new()\n        .route(\"/.setup/api/status\", get(handle_status))\n        .route(\"/.setup/api/complete\", post(handle_complete))\n        .with_state(state)\n}\nasync fn handle_complete(\n    State(state): State<Arc<SetupState>>,\n    Json(req): Json<SetupRequest>,\n) -> Response {\n    todo!()\n}\n",
                ),
                (
                    "server/src/multi/setup.rs",
                    "/// One space.\n#[derive(Debug, Clone, Deserialize)]\n#[serde(rename_all = \"camelCase\")]\npub struct FirstSpace {\n    pub name: String,\n    #[serde(default)]\n    pub folder: String,\n}\n\n/// The admin account.\n#[derive(Debug, Clone, Deserialize)]\n#[serde(rename_all = \"camelCase\")]\npub struct SetupRequest {\n    #[serde(default)]\n    pub primary_url: Option<String>,\n    pub admin_username: String,\n    pub admin_password: String,\n    #[serde(default)]\n    pub admin_full_name: String,\n    #[serde(default)]\n    pub space: Option<FirstSpace>,\n}\n",
                ),
            ],
        );
        let w = crate::writescan::scan_writes(&d);
        assert!(first_user_path("/.setup/api/complete"));
        assert!(!first_user_path("/api/jobs/complete"));
        assert!(token_signup(&d, &w).is_none());
        let a = setup_route(&d, &w).unwrap();
        let (path, body) = a.first.clone().unwrap();
        assert_eq!(path, "/.setup/api/complete", "{}", a.why);
        let b: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            b,
            serde_json::json!({"adminUsername": "hydodrive", "adminPassword": "Hydo-drive-pass-1"}),
            "{body}"
        );
        assert!(a.why.contains("its body from the code"), "{}", a.why);
        let reg = w
            .routes
            .iter()
            .find(|r| r.path == "/.auth/register")
            .unwrap();
        assert!(foreign_route(&d, reg));
        // the struct's fields as serde names them
        let f = crate::bodyscan::serde_body(
            &d,
            w.routes
                .iter()
                .find(|r| r.path == "/.setup/api/complete")
                .unwrap(),
        )
        .unwrap();
        let names: Vec<(&str, bool)> = f.iter().map(|x| (x.name.as_str(), x.required)).collect();
        assert_eq!(
            names,
            [
                ("primaryUrl", false),
                ("adminUsername", true),
                ("adminPassword", true),
                ("adminFullName", false),
                ("space", false),
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 550 (tentative number): an API key that the app reads from a file and writes
    /// there when it is missing (Etherpad's `./APIKEY.txt`): the key of the file that the
    /// Compose file binds goes with every request, in the header that the code compares; a
    /// file that nothing binds is named in what --auto says.
    #[test]
    fn an_api_key_from_a_file_that_the_app_writes() {
        let files = [
            (
                "src/node/handler/APIKeyHandler.ts",
                "import fs from 'fs';\nconst apikeyFilename = () => makeAbsolute(argv.apikey || './APIKEY.txt');\nexport const loadApiKey = () => {\n  try { apikey = fs.readFileSync(apikeyFilename(), 'utf8'); return; } catch (e) {}\n  const generated = randomString(32);\n  fs.writeFileSync(apikeyFilename(), generated, {encoding: 'utf8', flag: 'wx'});\n};\n",
            ),
            (
                "src/node/handler/APIHandler.ts",
                "export const handle = (fields) => {\n  fields.apikey = fields.apikey || fields.api_key || fields.authorization;\n};\n",
            ),
            (
                "src/node/hooks/pads.js",
                "const express = require('express');\nconst app = express();\napp.post('/api/pads', pads.add);\n",
            ),
            ("APIKEY.txt", "hydo-test-key-0123456789\n"),
            ("hydo/README", "x\n"),
        ];
        let d = tree("apikey-file", &files);
        assert_eq!(
            key_file(&d),
            Some(KeyFile {
                name: "./APIKEY.txt".into(),
                at: "src/node/handler/APIKeyHandler.ts:2".into(),
                header: Some("Authorization".into()),
            })
        );
        let manifest = "format: 1\nname: ep\nroot:\n  files:\n    - {src: ../APIKEY.txt, dst: /etc/hydo/compose/bind/0-APIKEY.txt}\nservices:\n  - name: app\n    image_ref: \"example/pads:1\"\n    port: 9001\n    addr: 10.89.0.11\n    env:\n      ADMIN_PASSWORD: \"pw-1\"\n    mounts:\n      - {src: /etc/hydo/compose/bind/0-APIKEY.txt, dst: /opt/pads/APIKEY.txt}\n";
        assert_eq!(
            bound_text(manifest, &d.join("hydo"), "app", "APIKEY.txt").as_deref(),
            Some("hydo-test-key-0123456789\n")
        );
        let g = generate(manifest, &d).unwrap();
        assert_eq!(
            g.plan.matches("  header Authorization:").count(),
            1,
            "{}",
            g.plan
        );
        assert!(
            g.plan
                .contains("  service app\n  header Authorization: hydo-test-key-0123456789\n"),
            "{}",
            g.plan
        );
        assert!(
            g.said
                .iter()
                .any(|l| l.contains("the API key that the Compose file binds at ./APIKEY.txt")),
            "{:?}",
            g.said
        );
        // nothing binds it: --auto says where the code reads it
        let unbound = manifest
            .replace("    mounts:\n      - {src: /etc/hydo/compose/bind/0-APIKEY.txt, dst: /opt/pads/APIKEY.txt}\n", "");
        let g = generate(&unbound, &d).unwrap();
        assert!(!g.plan.contains("hydo-test-key"), "{}", g.plan);
        assert!(
            g.said.iter().any(|l| l.starts_with(
                "the code reads an API key from ./APIKEY.txt (src/node/handler/APIKeyHandler.ts:2)"
            ) && l.ends_with("in the header Authorization")),
            "{:?}",
            g.said
        );
        // a header that the code names
        let e = tree(
            "apikey-file-header",
            &[
                files[0],
                ("src/auth.go", "func check(r *http.Request) bool { return r.Header.Get(\"X-Api-Key\") == key }\n"),
            ],
        );
        assert_eq!(key_file(&e).unwrap().header.as_deref(), Some("X-Api-Key"));
        // a name in a string without a file's extension is no key file
        let f = tree(
            "apikey-file-none",
            &[(
                "src/a.ts",
                "fs.readFileSync(x); fs.writeFileSync(y); const k = 'apikey';\n",
            )],
        );
        assert_eq!(key_file(&f), None);
        for x in [d, e, f] {
            let _ = std::fs::remove_dir_all(&x);
        }
    }

    /// Milestone 550 (tentative number): a description without security whose write documents a
    /// `403` and which has a sign-in operation (Shiori's) signs in as the guide's default account.
    #[test]
    fn a_write_that_the_description_refuses_without_a_sign_in() {
        let spec = r##"{"swagger":"2.0","basePath":"/","paths":{
          "/api/v1/auth/login":{"post":{"consumes":["application/json"],"parameters":[{"in":"body","name":"payload","schema":{"$ref":"#/definitions/Login"}}],
            "responses":{"200":{"schema":{"$ref":"#/definitions/LoginAnswer"}}}}},
          "/api/v1/tags":{"get":{"responses":{"200":{"schema":{"type":"array","items":{"$ref":"#/definitions/Tag"}}},"403":{"description":"no"}}},
                          "post":{"parameters":[{"in":"body","name":"tag","schema":{"$ref":"#/definitions/Tag"}}],
                                  "responses":{"201":{"schema":{"$ref":"#/definitions/Tag"}},"403":{"description":"Token not provided/invalid"}}}},
          "/api/v1/tags/{id}":{"get":{"parameters":[{"in":"path","name":"id","required":true,"type":"integer"}],
            "responses":{"200":{"schema":{"$ref":"#/definitions/Tag"}},"403":{"description":"no"}}}}},
          "definitions":{"Tag":{"type":"object","properties":{"id":{"type":"integer"},"name":{"type":"string"}}},
            "Login":{"type":"object","properties":{"username":{"type":"string"},"password":{"type":"string"},"remember_me":{"type":"boolean"}}},
            "LoginAnswer":{"type":"object","properties":{"token":{"type":"string"},"session":{"type":"string"}}}}}"##;
        let d = tree(
            "refuses-anonymous",
            &[
                ("docs/swagger/swagger.json", spec),
                (
                    "docs/Usage.md",
                    "Since this is our first time, we can use the default user to access web interface:\n\n```\nusername: shiori\npassword: gopher\n```\n",
                ),
            ],
        );
        let m = "services:\n  - name: shiori\n    image: example/bookmarks:1\n    addr: 10.89.0.11\n    port: 8080\n";
        let g = generate(m, &d).unwrap();
        assert!(
            g.plan.contains(
                r#"  login POST /api/v1/auth/login {"username":"shiori","password":"gopher"}"#
            ) && g.plan.contains("  token auto\n  write POST /api/v1/tags "),
            "{}",
            g.plan
        );
        assert!(
            g.said.iter().any(|l| l.contains("which the description refuses without a sign-in, signed in as the default account that docs/Usage.md:4 documents")),
            "{:?}",
            g.said
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 550 (tentative number): a default account in a code block after the line that
    /// speaks of it (Shiori's docs/Usage.md), and a code block without a password is none.
    #[test]
    fn a_default_account_in_a_code_block() {
        let d = tree(
            "default-in-block",
            &[(
                "docs/Usage.md",
                "## Using Web Interface\n\nSince this is our first time, we don't have any account registered yet. With that said, we can use the default user to access web interface:\n\n```\nusername: shiori\npassword: gopher\n```\n\nOnce login succeed you will be able to use the web interface.\n",
            )],
        );
        assert_eq!(
            documented_default(&d),
            Some(("shiori".into(), "gopher".into(), "docs/Usage.md:6".into()))
        );
        let e = tree(
            "default-in-block-none",
            &[(
                "docs/Usage.md",
                "The default user is made at the first start:\n\n```sh\nshiori add --user=<your name>\nshiori server\n```\n",
            )],
        );
        assert_eq!(documented_default(&e), None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&e);
    }

    /// Milestone 493 (tentative number): a Next.js app whose default account its README
    /// documents; the sign-in's and the create's bodies come from their zod objects, and a
    /// create whose enumeration names constants is left out.
    #[test]
    fn a_default_account_that_the_guide_documents() {
        let d = tree(
            "first-user-next",
            &[
                (
                    "README.md",
                    "# App\n\nThe build step will create tables in your database. It will also create a login user with username **admin** and password **umami**. You will be required to change this password.\n",
                ),
                (
                    "src/app/api/auth/login/route.ts",
                    "import { loginRequestSchema } from './schema';\nexport async function POST(request: Request) {\n  const { body, error } = await parseRequest(request, loginRequestSchema, { skipAuth: true });\n}\n",
                ),
                (
                    "src/app/api/auth/login/schema.ts",
                    "import { z } from 'zod';\nexport const loginRequestSchema = z\n  .object({\n    username: z.string().meta({ description: 'The user name.' }),\n    password: z.string(),\n  });\n",
                ),
                (
                    "src/app/api/batch/route.ts",
                    "export async function POST(request: Request) {\n  const schema = z.object({ events: z.array(z.any()) });\n}\n",
                ),
                (
                    "src/app/api/boards/route.ts",
                    "export async function POST(request: Request) {\n  const schema = z.object({\n    type: z.enum([BOARD_TYPES.mixed]).or(z.literal('open')),\n    name: z.string().max(100),\n  });\n}\n",
                ),
                (
                    "src/app/api/boards/[boardId]/route.ts",
                    "export async function GET(request: Request) {}\nexport async function DELETE(request: Request) {}\n",
                ),
                (
                    "src/app/api/websites/route.ts",
                    "import { createWebsiteRequestSchema } from './request-schema';\nexport async function GET(request: Request) {}\n\nexport async function POST(request: Request) {\n  const { auth, body, error } = await parseRequest(request, createWebsiteRequestSchema);\n}\n",
                ),
                (
                    "src/app/api/websites/request-schema.ts",
                    "export const createWebsiteRequestSchema = z\n  .object({\n    name: z.string().trim().min(1).max(100),\n    domain: z.string().trim().regex(DOMAIN_REGEX).max(500),\n    teamId: z.uuid().nullable().optional(),\n  });\n",
                ),
                (
                    "src/app/api/websites/[websiteId]/route.ts",
                    "export async function GET(request: Request) {}\nexport async function POST(request: Request) {}\nexport async function DELETE(request: Request) {}\n",
                ),
            ],
        );
        assert_eq!(
            documented_default(&d),
            Some(("admin".into(), "umami".into(), "README.md:3".into()))
        );
        let w = crate::writescan::scan_writes(&d);
        let (lines, how, sure) = first_user_signin(&d, None, &w).unwrap();
        assert!(sure, "{how}");
        assert_eq!(
            lines[1..],
            [
                r#"  login POST /api/auth/login {"username":"admin","password":"umami"}"#,
                "  token auto",
            ]
        );
        let (l, why) = from_routes(&d, &w).unwrap();
        assert_eq!(
            l,
            [
                r#"  write POST /api/websites {"name":"{v}","domain":"{v}.example.com"}"#,
                "  sid json id",
                "  read /api/websites/{sid}",
            ],
            "{why}"
        );
        // a guide's placeholder is no account
        let p = tree(
            "first-user-placeholder",
            &[(
                "README.md",
                "Log in with the username `<your-user>` and the password `your-password`.\nThe default user is set by ADMIN_USER.\n",
            )],
        );
        assert_eq!(documented_default(&p), None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&p);
    }

    /// Milestone 493 (tentative number): a Swagger 2.0 description whose `PUT` of a collection
    /// makes an item and whose register operation makes the first user; a path parameter at
    /// the root (`/{username}/avatar`) does not hide the operation's security.
    #[test]
    fn a_first_user_that_the_description_registers() {
        let d = tree(
            "first-user-swagger",
            &[(
                "pkg/swagger/swagger.json",
                r##"{"swagger":"2.0","basePath":"/api/v1",
                  "securityDefinitions":{"JWTKeyAuth":{"type":"apiKey","in":"header","name":"Authorization"}},
                  "paths":{
                    "/{username}/avatar":{"get":{"parameters":[{"in":"path","name":"username"}]}},
                    "/filters":{"put":{"security":[{"JWTKeyAuth":[]}],"parameters":[{"in":"body","name":"f","schema":{"type":"object"}}]}},
                    "/filters/{id}":{"get":{"security":[{"JWTKeyAuth":[]}]}},
                    "/labels":{"put":{"security":[{"JWTKeyAuth":[]}],"parameters":[{"in":"body","name":"label","schema":{"$ref":"#/definitions/Label"}}],
                                      "responses":{"201":{"schema":{"$ref":"#/definitions/Label"}}}}},
                    "/labels/{id}":{"get":{"security":[{"JWTKeyAuth":[]}]},
                                    "put":{"security":[{"JWTKeyAuth":[]}],"parameters":[{"in":"path","name":"id"},{"in":"body","name":"label","schema":{"$ref":"#/definitions/Label"}}]}},
                    "/register":{"post":{"parameters":[{"in":"body","name":"c","schema":{"$ref":"#/definitions/Register"}}]}},
                    "/login":{"post":{"parameters":[{"in":"body","name":"c","schema":{"$ref":"#/definitions/Login"}}],
                                      "responses":{"200":{"schema":{"type":"object","properties":{"token":{"type":"string"}}}}}}}
                  },
                  "definitions":{
                    "Label":{"type":"object","properties":{"id":{"type":"integer"},"title":{"type":"string"}}},
                    "Register":{"type":"object","properties":{"username":{"type":"string"},"email":{"type":"string"},"password":{"type":"string"}}},
                    "Login":{"type":"object","properties":{"username":{"type":"string"},"password":{"type":"string"},"totp_passcode":{"type":"string"}}}
                  }}"##,
            )],
        );
        let m = "services:\n  - name: app\n    image: example/app:1\n    addr: 10.89.0.11\n    port: 3456\n    env:\n      APP_SECRET: x\n";
        let g = generate(m, &d).unwrap();
        let want = [
            r#"  firstuser POST /api/v1/register {"username":"hydodrive","email":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}"#,
            r#"  login POST /api/v1/login {"username":"hydodrive","password":"Hydo-drive-pass-1"}"#,
            "  token auto",
            r#"  write PUT /api/v1/labels {"title":"{v}"}"#,
            "  sid json id",
            "  read /api/v1/labels/{sid}",
        ];
        for w in want {
            assert!(g.plan.contains(&format!("\n{w}\n")), "{w}\n{}", g.plan);
        }
        hydo_drive_parses(&g.plan);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A plan that the generator writes is one that hydo-drive's parser takes: the lines that it
    /// knows (`firstuser`, `token auto`, `read POST`) in the right places.
    fn hydo_drive_parses(plan: &str) {
        let r = plan
            .lines()
            .skip_while(|l| !l.starts_with("resource "))
            .collect::<Vec<_>>();
        assert!(r.iter().any(|l| l.starts_with("  login ")), "{plan}");
        let logins = r.iter().filter(|l| l.starts_with("  login ")).count();
        let first = r
            .iter()
            .position(|l| l.starts_with("  firstuser "))
            .unwrap_or(0);
        let login = r.iter().position(|l| l.starts_with("  login ")).unwrap();
        assert!(first < login && logins >= 1, "{plan}");
        assert!(r.contains(&"  token auto"), "{plan}");
    }

    /// Milestone 479 (tentative number): a secret that a service's log names at its refused
    /// start gets a test secret; a placeholder that the import did not know, or a missing one.
    #[test]
    fn a_secret_named_by_a_refused_start() {
        let dir = std::env::temp_dir().join(format!("hydo-secret-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let m = "format: 1\nname: x\nservices:\n  - name: app\n    image_ref: \"x:1\"\n    env:\n      APP_SECRET: \"not-a-known-placeholder\"\n      DATABASE_URL: \"postgres://a\"\n  - name: db\n    image_ref: \"postgres:16\"\n    env:\n      POSTGRES_PASSWORD: \"pw\"\n";
        std::fs::write(
            dir.join("logs/app.log"),
            "[Nest] ERROR property APP_SECRET has failed the following constraints: minLength\n",
        )
        .unwrap();
        let (t, what) = secret_from_logs(m, &dir).unwrap();
        let want = hydo_compose::interp::secret_of_form(
            "APP_SECRET",
            hydo_compose::interp::SecretForm::Hex(64),
        );
        assert!(
            t.contains(&format!(
                "      APP_SECRET: \"{want}\"   # hydo onboard --auto: app refused it"
            )),
            "{t}"
        );
        assert!(t.contains("      DATABASE_URL: \"postgres://a\"\n"), "{t}");
        assert!(what.contains("app refused APP_SECRET"), "{what}");
        // the same again changes nothing
        assert!(secret_from_logs(&t, &dir).is_none());
        // a warning refuses nothing
        std::fs::write(
            dir.join("logs/app.log"),
            "WARN models.session :: SESSION_SECRET_KEY is not set; session keys are stored without a signature\n",
        )
        .unwrap();
        assert!(secret_from_logs(m, &dir).is_none());
        // a secret that the service lacks, with the length that the log asks
        std::fs::write(
            dir.join("logs/app.log"),
            "Error: JWT_SECRET is required and must be at least 48 characters\n",
        )
        .unwrap();
        let (t2, _) = secret_from_logs(m, &dir).unwrap();
        let jwt = hydo_compose::interp::secret_of_form(
            "JWT_SECRET",
            hydo_compose::interp::SecretForm::Hex(48),
        );
        assert!(t2.contains(&format!("      JWT_SECRET: \"{jwt}\"")), "{t2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 479 (tentative number): each service's own log names its folders; a service
    /// that exited at its start without a named cause gets a container's writable root.
    #[test]
    fn read_only_folders_by_service_and_an_exit_without_a_cause() {
        let dir = std::env::temp_dir().join(format!("hydo-ro-svc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let m = "format: 1\nname: x\nservices:\n  - name: web\n    image_ref: \"x:1\"\n  - name: worker\n    image_ref: \"x:1\"\n";
        std::fs::write(
            dir.join("logs/worker.log"),
            "Error: EROFS: read-only file system, open '/app/tmp/cache/x.json'\n",
        )
        .unwrap();
        assert_eq!(
            read_only_by_service(&dir, m, "", Some("web")),
            vec![("worker".to_string(), vec!["/app/tmp/cache".to_string()])]
        );
        std::fs::remove_file(dir.join("logs/worker.log")).unwrap();
        assert_eq!(
            read_only_by_service(&dir, m, "/etc/group: Read-only file system", Some("web")),
            vec![("web".to_string(), vec!["/etc/group".to_string()])]
        );
        std::fs::write(
            dir.join("result.json"),
            r#"{"verdict":{"kind":"error","text":"ERROR service start (web)"},"diagnosis":{"failure":"service-exited"}}"#,
        )
        .unwrap();
        assert!(exited_at_start(&dir));
        std::fs::write(
            dir.join("result.json"),
            r#"{"verdict":{"kind":"error","text":"ERROR service start (web)"},"diagnosis":{"failure":"service-not-ready"}}"#,
        )
        .unwrap();
        assert!(!exited_at_start(&dir));
        // the system's files and a file at the root's top
        assert_eq!(
            read_only_dirs("chown: /etc/group: Read-only file system\ntouch: /metabase.db: Read-only file system\n"),
            vec!["/etc/group".to_string(), "/".to_string()]
        );
        assert!(read_only_hints("touch: /metabase.db: Read-only file system").is_empty());
        assert_eq!(
            out_of_memory("x\nAborting due to java.lang.OutOfMemoryError: Java heap space\n")
                .as_deref(),
            Some("Aborting due to java.lang.OutOfMemoryError: Java heap space")
        );
        assert!(out_of_memory("maxmemory 100mb\n").is_none());
        assert!(image_service(m, "web"));
        assert!(!image_service(
            "services:\n  - name: web\n    cmd: [x]\n",
            "web"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 496 (tentative number): the collection that the app is about scores highest,
    /// with the route lists of real apps (`hydo rules scan --kind writes --all`, writes and the
    /// POST reads left out) and their READMEs' heads.
    #[test]
    fn the_apps_main_item_scores_highest() {
        let count = |list: &str, col: &str| {
            list.split_whitespace()
                .filter(|p| *p == col || p.starts_with(&format!("{col}/")))
                .count()
        };
        // Docmost 0.98.1: a wiki; its README's features name spaces, groups, comments and page
        // history
        let docmost = "/api/attachments/delete /api/attachments/remove-icon /api/attachments/rename-diagram /api/attachments/upload-image /api/comments/create /api/comments/delete /api/comments/update /api/favorites/add /api/favorites/remove /api/files/upload /api/groups/create /api/groups/delete /api/groups/members/add /api/groups/members/remove /api/groups/members /api/groups/update /api/integrations/uninstall /api/notifications/mark-all-read /api/notifications/mark-read /api/pages/create /api/pages/delete /api/pages/import /api/pages/import-zip /api/pages/labels/add /api/pages/labels/remove /api/pages/labels /api/pages/move /api/pages/move-to-space /api/pages/update /api/public-spaces/publish /api/shares/create /api/shares/delete /api/shares/update /api/spaces/archive /api/spaces/create /api/spaces/delete /api/spaces/members/add /api/spaces/members/change-role /api/spaces/members/remove /api/spaces/members /api/spaces/update /api/users/update /api/workspace/invites/accept /api/workspace/invites/create /api/workspace/invites/link /api/workspace/invites/revoke /api/workspace/invites /api/workspace/invites/resend /api/workspace/members/activate /api/workspace/members/change-role /api/workspace/members/deactivate /api/workspace/members/delete /api/workspace/members /api/workspace/update /api/attachments/diagram-draft /api/attachments/diagram-history /api/attachments/discard-diagram-draft /api/comments /api/comments/resolve /api/favorites /api/favorites/ids /api/file-tasks /api/groups /api/integrations/connections /api/integrations/installed /api/integrations/unfurl /api/labels /api/labels/pages /api/notifications /api/pages/attachments /api/pages/backlinks /api/pages/created-by-user /api/pages/duplicate /api/pages/history /api/pages/recent /api/pages/sidebar-pages /api/pages/transclusion/references /api/pages/transclusion/unsync-reference /api/pages/trash /api/pages/unwatch /api/public-spaces /api/public-spaces/for-space /api/public-spaces/tree /api/shares /api/shares/for-page /api/shares/tree /api/spaces/trash /api/spaces/unarchive /api/spaces/unwatch /api/spaces/watched-ids /api/users/me /api/users/recent-pages /api/users/spaces /api/pages/restore /api/spaces/restore /api/comments/info /api/file-tasks/info /api/files/info /api/groups/info /api/labels/query-pages /api/pages/backlinks-count /api/pages/breadcrumbs /api/pages/history/info /api/pages/info /api/pages/recently-updated /api/pages/transclusion/lookup /api/pages/watch /api/pages/watch-status /api/shares/info /api/spaces /api/spaces/info /api/spaces/watch /api/spaces/watch-status /api/users/info /api/pages/export /api/spaces/export";
        let d = tree(
            "main-docmost",
            &[(
                "README.md",
                "<div align=\"center\">\n    <h1><b>Docmost</b></h1>\n    <p>\n        Open-source collaborative wiki and documentation software.\n        <a href=\"https://docmost.com\"><strong>Website</strong></a>\n    </p>\n</div>\n\n## Features\n\n- Real-time collaboration\n- Spaces\n- Permissions management\n- Groups\n- Comments\n- Page history\n- File attachments\n",
            )],
        );
        let h = MainHints::of(&d);
        let score = |col: &str, fields: usize| main_score(&h, col, count(docmost, col), fields);
        let pages = score("/api/pages", 2);
        for (other, f) in [
            ("/api/spaces", 3),
            ("/api/groups", 2),
            ("/api/comments", 2),
            ("/api/shares", 1),
        ] {
            assert!(
                pages > score(other, f),
                "pages {pages}, {other} {}",
                score(other, f)
            );
        }
        // Metabase 0.66.1's description: the operations under each collection, and its README,
        // which names dashboards and questions
        let d2 = tree(
            "main-metabase",
            &[(
                "README.md",
                "# Metabase\n\n[Metabase](https://www.metabase.com) is the easy, open-source way for everyone in your company to ask questions and learn from data.\n\n![Metabase Product Screenshot](./docs/images/x.png)\n\n## Key Features\n\n- Build handsome, interactive [dashboards](https://www.metabase.com/docs/latest/dashboards/introduction) with filters.\n- Use [documents](https://www.metabase.com/docs/x) for long-form data analysis.\n",
            )],
        );
        let h = MainHints::of(&d2);
        let dash = main_score(&h, "/api/dashboard", 26, 1);
        for (other, ops, f) in [
            ("/api/card", 20, 4),
            ("/api/database", 24, 3),
            ("/api/collection", 18, 1),
            ("/api/user", 12, 1),
            ("/api/document", 10, 2),
            ("/api/ee/tenant", 6, 2),
        ] {
            assert!(
                dash > main_score(&h, other, ops, f),
                "dashboard {dash}, {other} {}",
                main_score(&h, other, ops, f)
            );
        }
        // Umami 3.5.1's Next.js routes: websites hold most of them
        let umami = "/api/boards /api/boards/{boardId} /api/boards/{boardId} /api/boards/{boardId}/clone /api/boards/{boardId}/shares /api/links /api/links/{linkId} /api/links/{linkId} /api/links/{linkId}/shares /api/pixels /api/pixels/{pixelId} /api/pixels/{pixelId} /api/pixels/{pixelId}/shares /api/teams /api/teams/{teamId} /api/teams/{teamId} /api/teams/join /api/teams/{teamId}/users /api/users /api/users/{userId} /api/users/{userId} /api/websites /api/websites/{websiteId} /api/websites/{websiteId} /api/websites/{websiteId}/annotations /api/websites/{websiteId}/annotations/{annotationId} /api/websites/{websiteId}/annotations/{annotationId} /api/websites/{websiteId}/errors/{issueId} /api/websites/{websiteId}/funnels /api/websites/{websiteId}/funnels/{funnelId} /api/websites/{websiteId}/funnels/{funnelId} /api/websites/{websiteId}/goals /api/websites/{websiteId}/goals/{goalId} /api/websites/{websiteId}/goals/{goalId} /api/websites/{websiteId}/replays/saved/{replayId} /api/websites/{websiteId}/reset /api/websites/{websiteId}/segments /api/websites/{websiteId}/segments/{segmentId} /api/websites/{websiteId}/segments/{segmentId} /api/websites/{websiteId}/shares /api/websites/{websiteId}/transfer";
        let h = MainHints::default();
        let web = main_score(&h, "/api/websites", count(umami, "/api/websites"), 2);
        for other in ["/api/links", "/api/boards", "/api/pixels", "/api/teams"] {
            assert!(
                web > main_score(&h, other, count(umami, other), 2),
                "{other}"
            );
        }
        // the words: a plural, an API's version prefix, and a collection under another
        assert_eq!(singular("categories"), "category");
        assert_eq!(singular("boxes"), "box");
        assert_eq!(singular("native-query-snippets"), "nativequerysnippet");
        assert_eq!(singular("status"), "statu");
        assert_eq!(main_score(&h, "/api/v1/albums", 0, 0), 3);
        assert_eq!(main_score(&h, "/api/v1/albums/photos", 0, 0), 0);
        assert_eq!(main_score(&h, "/api/v1/labels", 0, 0), 3 - 15);
        // Milestone 501 (tentative number): a connection to an outside database
        assert_eq!(main_score(&h, "/api/database", 0, 0), 3 - 15);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
    }

    /// Milestone 501 (tentative number): a NestJS board app whose cards are made under a
    /// board's path and read at the top of the API: the README names cards, so the plan makes a
    /// board first and writes cards in it. Without the README's word, boards stay the item.
    #[test]
    fn a_card_under_a_board_that_a_setup_line_makes() {
        let files = |readme: &'static str| -> Vec<(&'static str, &'static str)> {
            vec![
                ("README.md", readme),
                (
                    "src/main.ts",
                    "import { NestFactory } from '@nestjs/core';\nasync function bootstrap() {\n  const app = await NestFactory.create(AppModule);\n  app.setGlobalPrefix('api');\n}\n",
                ),
                (
                    "src/board/board.controller.ts",
                    "import { Controller, Get, Post, Patch, Delete, Body } from '@nestjs/common';\nimport { CreateBoardDto } from './dto/create-board.dto';\nimport { CreateCardDto } from './dto/create-card.dto';\n@Controller('boards')\nexport class BoardController {\n  @Post()\n  create(@Body() dto: CreateBoardDto) {}\n  @Get(':id')\n  findOne() {}\n  @Patch(':id')\n  update(@Body() dto: CreateBoardDto) {}\n  @Delete(':id')\n  remove() {}\n  @Post(':boardId/cards')\n  addCard(@Body() dto: CreateCardDto) {}\n}\n",
                ),
                (
                    "src/board/dto/create-board.dto.ts",
                    "export class CreateBoardDto {\n  @IsString()\n  @IsNotEmpty()\n  name: string;\n}\n",
                ),
                (
                    "src/board/dto/create-card.dto.ts",
                    "export class CreateCardDto {\n  @IsString()\n  @IsNotEmpty()\n  title: string;\n  @IsOptional()\n  @IsString()\n  description?: string;\n}\n",
                ),
                (
                    "src/card/card.controller.ts",
                    "import { Controller, Get, Patch, Delete, Body } from '@nestjs/common';\n@Controller('cards')\nexport class CardController {\n  @Get(':id')\n  findOne() {}\n  @Patch(':id')\n  update(@Body() dto: any) {}\n  @Delete(':id')\n  remove() {}\n}\n",
                ),
            ]
        };
        let d = tree(
            "nested-cards",
            &files("# Kanban\n\nMove cards across the columns of a board.\n"),
        );
        let w = crate::writescan::scan_writes(&d);
        let (l, why) = from_routes(&d, &w).unwrap();
        assert_eq!(
            l,
            [
                r#"  setup POST /api/boards {"name":"{v}"}"#,
                "  keep board id",
                r#"  write POST /api/boards/{board}/cards {"title":"{v}","description":"{v}"}"#,
                "  sid json id",
                "  read /api/cards/{sid}",
            ],
            "{why}"
        );
        assert!(
            why.contains("in /api/boards that a setup line makes"),
            "{why}"
        );
        let d2 = tree("nested-cards-2", &files("# Kanban\n\nA tool for teams.\n"));
        let w = crate::writescan::scan_writes(&d2);
        let (l, why) = from_routes(&d2, &w).unwrap();
        assert_eq!(l[0], r#"  write POST /api/boards {"name":"{v}"}"#, "{why}");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
    }

    /// Milestone 501 (tentative number): a NestJS app without an OpenAPI description whose
    /// setup body requires a token that its public status read gives: the route scan lists the
    /// `GET` routes too, and the plan reads the token first, from the read whose code names it,
    /// then the one beside the setup.
    #[test]
    fn a_setup_token_from_a_get_route_of_the_code() {
        let d = tree(
            "setup-token-routes",
            &[
                (
                    "src/main.ts",
                    "import { NestFactory } from '@nestjs/core';\nasync function bootstrap() {\n  const app = await NestFactory.create(AppModule);\n  app.setGlobalPrefix('api');\n}\n",
                ),
                (
                    "src/onboarding/onboarding.controller.ts",
                    "import { Controller, Get, Post, Body } from '@nestjs/common';\nimport { SetupInstanceDto } from './dto/setup-instance.dto';\n@Controller('onboarding')\nexport class OnboardingController {\n  @Get('version')\n  version() {\n    return { version: '1' };\n  }\n\n  @Get('status')\n  async getStatus() {\n    const needsSetup = await this.service.needsSetup();\n    return { needsSetup, setupToken: await this.service.token() };\n  }\n\n  @Post('setup')\n  async setup(@Body() dto: SetupInstanceDto) {}\n}\n",
                ),
                (
                    "src/onboarding/dto/setup-instance.dto.ts",
                    "export class SetupInstanceDto {\n  @IsNotEmpty()\n  @IsString()\n  adminUsername: string;\n  @IsNotEmpty()\n  @MinLength(8)\n  adminPassword: string;\n  @IsOptional()\n  @IsEmail()\n  adminEmail?: string;\n  @IsNotEmpty()\n  @IsString()\n  setupToken: string;\n}\n",
                ),
                (
                    "src/settings/settings.controller.ts",
                    "import { Controller, Get } from '@nestjs/common';\n@Controller('settings')\nexport class SettingsController {\n  @Get('config')\n  config() {\n    return {};\n  }\n}\n",
                ),
            ],
        );
        let w = crate::writescan::scan_writes(&d);
        // the scan of the writes lists no read
        assert!(w.routes.iter().all(|r| r.method != "GET"));
        let gets: Vec<String> = crate::writescan::scan_gets(&d)
            .iter()
            .map(|r| r.path.clone())
            .collect();
        for p in [
            "/api/onboarding/status",
            "/api/onboarding/version",
            "/api/settings/config",
        ] {
            assert!(gets.iter().any(|g| g == p), "{p} in {gets:?}");
        }
        let a = setup_route(&d, &w).unwrap();
        assert_eq!(
            a.before,
            vec![
                "  firstuser GET /api/onboarding/status",
                "  keep setuptoken setupToken",
                "  firstuser GET /api/onboarding/version",
                "  keep setuptoken setupToken",
                "  firstuser GET /api/settings/config",
                "  keep setuptoken setupToken",
            ],
            "{}",
            a.why
        );
        let (path, body) = a.first.clone().unwrap();
        assert_eq!(path, "/api/onboarding/setup");
        let b: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(b["setupToken"], "{setuptoken}", "{body}");
        assert!(
            a.why.contains("with the setupToken that its handler's code names, read from GET /api/onboarding/status"),
            "{}",
            a.why
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 501 (tentative number): a to-do app's description in the shape of Vikunja's
    /// (Swagger 2.0, a `PUT` that makes an item): a task is made under a project's path and read
    /// at the top of the API. The README names tasks, so the plan writes tasks in a project that
    /// a setup line makes, not projects. The task's optional times, counts and the fields that
    /// the server sets stay out of its body, and an enumeration behind `allOf` is a number.
    #[test]
    fn a_task_under_a_project_that_a_setup_line_makes() {
        use serde_json::json;
        let op = |summary: &str, body: Option<&str>, answer: &str| {
            let mut params =
                vec![json!({"name": "id", "in": "path", "required": true, "type": "integer"})];
            if let Some(b) = body {
                params.push(json!({"name": "x", "in": "body", "required": true, "schema": {"$ref": format!("#/definitions/{b}")}}));
            }
            json!({"summary": summary, "parameters": params,
                   "responses": {"200": {"schema": {"$ref": format!("#/definitions/{answer}")}}}})
        };
        let task_props = json!({
            "id": {"type": "integer"},
            "title": {"type": "string", "minLength": 1},
            "description": {"type": "string"},
            "done": {"type": "boolean"},
            "done_at": {"type": "string", "description": "This field is system-controlled and cannot be set via API."},
            "due_date": {"type": "string", "description": "The time when the task is due."},
            "startedAt": {"type": "string"},
            "index": {"type": "integer", "description": "The task index, calculated per project"},
            "comment_count": {"type": "integer"},
            "priority": {"type": "integer"},
            "repeat_mode": {"allOf": [{"$ref": "#/definitions/RepeatMode"}], "description": "how it repeats"},
            "project_id": {"type": "integer"},
            "created": {"type": "string"}
        });
        let spec = as_openapi3(json!({
            "swagger": "2.0",
            "basePath": "/api/v1",
            "definitions": {
                "Project": {"type": "object", "properties": {
                    "id": {"type": "integer"}, "title": {"type": "string"},
                    "parent_project_id": {"type": "integer"}, "is_archived": {"type": "boolean"}}},
                "Task": {"type": "object", "properties": task_props},
                "View": {"type": "object", "properties": {"id": {"type": "integer"}, "title": {"type": "string"}}},
                "Bucket": {"type": "object", "properties": {"id": {"type": "integer"}, "title": {"type": "string"}}},
                "RepeatMode": {"type": "integer", "enum": [0, 1, 2]},
                "Card": {"type": "object", "required": ["title", "board_id"], "properties": {
                    "id": {"type": "integer"}, "title": {"type": "string"}, "board_id": {"type": "integer"}}},
                "Board": {"type": "object", "properties": {"id": {"type": "integer"}, "name": {"type": "string"}}}
            },
            "paths": {
                "/projects": {"get": {"summary": "all"}, "put": {"summary": "Create a project",
                    "parameters": [{"name": "p", "in": "body", "schema": {"$ref": "#/definitions/Project"}}],
                    "responses": {"201": {"schema": {"$ref": "#/definitions/Project"}}}}},
                "/projects/{id}": {"get": op("one", None, "Project"), "post": op("update", Some("Project"), "Project"), "delete": op("delete", None, "Project")},
                "/projects/{id}/users": {"get": op("users", None, "Project"), "put": op("share", None, "Project")},
                "/projects/{id}/webhooks": {"get": op("hooks", None, "Project")},
                "/projects/{id}/background": {"get": op("bg", None, "Project"), "delete": op("bg", None, "Project")},
                "/projects/{id}/tasks": {"put": op("Create a task", Some("Task"), "Task")},
                "/projects/{id}/views": {"get": op("views", None, "View"), "put": op("Create a view", Some("View"), "View")},
                "/projects/{project}/views/{view}/buckets": {"get": op("buckets", None, "Bucket"), "put": op("Create a bucket", Some("Bucket"), "Bucket")},
                "/projects/{project}/views/{view}/buckets/{bucket}": {"get": op("one bucket", None, "Bucket")},
                "/tasks/{id}": {"get": op("Get one task", None, "Task"), "post": op("update", Some("Task"), "Task"), "delete": op("delete", None, "Task")},
                "/tasks/{id}/comments": {"get": op("comments", None, "Task")},
                "/tasks/{id}/labels": {"get": op("labels", None, "Task")}
            }
        }));
        let d = tree(
            "nested-todo",
            &[(
                "README.md",
                "# Todo\n\n> The task manager you actually own.\n\nPlease consider supporting the project.\n",
            )],
        );
        let (lines, why) = from_openapi_for(&spec, &MainHints::of(&d)).unwrap();
        assert_eq!(
            lines,
            vec![
                "  setup PUT /api/v1/projects {\"title\":\"{v}\"}",
                "  keep project id",
                "  write PUT /api/v1/projects/{project}/tasks {\"title\":\"{v}\",\"description\":\"{v}\",\"priority\":1,\"repeat_mode\":0}",
                "  sid json id",
                "  read /api/v1/tasks/{sid}",
            ],
            "{why}"
        );
        assert!(
            why.contains("PUT /projects/{id}/tasks and GET /tasks/{id}"),
            "{why}"
        );
        hydo_drive_parses(&format!(
            "resource r0 http a:1\n  login POST /api/v1/login {{\"username\":\"a\",\"password\":\"b\"}}\n  token auto\n{}\n",
            lines.join("\n")
        ));
        // a README that does not name tasks: projects hold most routes and stay the item
        let (lines, _) = from_openapi_for(&spec, &MainHints::default()).unwrap();
        assert_eq!(lines[0], "  write PUT /api/v1/projects {\"title\":\"{v}\"}");
        // two parents: a bucket of a view of a project; and a required id of an item at the
        // top of the API, made by a setup line first
        let paths = spec["paths"].as_object().unwrap();
        let (_, lines, why) = nested_create(
            &spec,
            "/api/v1",
            paths,
            &MainHints::default(),
            "/projects/{project}/views/{view}/buckets",
            "put",
        )
        .unwrap();
        assert_eq!(
            lines,
            vec![
                "  setup PUT /api/v1/projects {\"title\":\"{v}\"}",
                "  keep project id",
                "  setup PUT /api/v1/projects/{project}/views {\"title\":\"{v}\"}",
                "  keep view id",
                "  write PUT /api/v1/projects/{project}/views/{view}/buckets {\"title\":\"{v}\"}",
                "  sid json id",
                "  read /api/v1/projects/{project}/views/{view}/buckets/{sid}",
                "  list /api/v1/projects/{project}/views/{view}/buckets",
            ],
            "{why}"
        );
        let mut cards = spec.clone();
        cards["paths"]["/cards"] = json!({"post": {"summary": "Create a card",
            "requestBody": {"content": {"application/json": {"schema": {"$ref": "#/definitions/Card"}}}},
            "responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/definitions/Card"}}}}}}});
        cards["paths"]["/cards/{id}"] = json!({"get": {"summary": "one"}});
        cards["paths"]["/boards"] = json!({"post": {"summary": "Create a board",
            "requestBody": {"content": {"application/json": {"schema": {"$ref": "#/definitions/Board"}}}}}});
        let mut kept = Vec::new();
        let mut pre = Vec::new();
        let body = json_body(&cards, &cards["paths"]["/cards"]["post"]).unwrap();
        let text = body_with_refs(
            &cards,
            "",
            cards["paths"].as_object().unwrap(),
            &body,
            &mut pre,
            &mut kept,
        );
        assert_eq!(text, "{\"title\":\"{v}\",\"board_id\":{board}}");
        assert_eq!(
            pre,
            vec!["  setup POST /boards {\"name\":\"{v}\"}", "  keep board id"]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 496 (tentative number): a NestJS wiki whose page names its space by id: the
    /// page is the main item, so a setup line makes a space first and the write names it.
    #[test]
    fn a_page_in_a_space_that_a_setup_line_makes() {
        let d = tree(
            "main-pages",
            &[
                (
                    "README.md",
                    "# Wiki\n\nA collaborative wiki.\n\n## Features\n\n- Spaces\n- Groups\n- Page history\n",
                ),
                (
                    "src/main.ts",
                    "import { NestFactory } from '@nestjs/core';\nasync function bootstrap() {\n  const app = await NestFactory.create(AppModule);\n  app.setGlobalPrefix('api');\n}\n",
                ),
                (
                    "src/page/page.controller.ts",
                    "import { Controller, Post, Body } from '@nestjs/common';\nimport { CreatePageDto } from './dto/create-page.dto';\nimport { PageIdDto } from './dto/page.dto';\n@Controller('pages')\nexport class PageController {\n  @Post('create')\n  async create(\n    @Body() createPageDto: CreatePageDto,\n  ) {}\n  @Post('info')\n  async info(@Body() dto: PageIdDto) {}\n  @Post('update')\n  async update(@Body() dto: PageIdDto) {}\n  @Post('move')\n  async move(@Body() dto: PageIdDto) {}\n  @Post('history')\n  async history(@Body() dto: PageIdDto) {}\n  @Post('delete')\n  async remove(@Body() dto: PageIdDto) {}\n}\n",
                ),
                (
                    "src/page/dto/create-page.dto.ts",
                    "export class CreatePageDto {\n  @IsOptional()\n  @IsString()\n  title?: string;\n  @IsOptional()\n  @IsString()\n  parentPageId?: string;\n  @IsUUID()\n  spaceId: string;\n}\n",
                ),
                (
                    "src/page/dto/page.dto.ts",
                    "export class PageIdDto {\n  @IsString()\n  @IsNotEmpty()\n  pageId: string;\n}\n",
                ),
                (
                    "src/space/space.controller.ts",
                    "import { Controller, Post, Body } from '@nestjs/common';\nimport { CreateSpaceDto } from './dto/create-space.dto';\nimport { SpaceIdDto } from './dto/space-id.dto';\n@Controller('spaces')\nexport class SpaceController {\n  @Post('create')\n  createSpace(@Body() createSpaceDto: CreateSpaceDto) {}\n  @Post('info')\n  info(@Body() dto: SpaceIdDto) {}\n}\n",
                ),
                (
                    "src/space/dto/create-space.dto.ts",
                    "export class CreateSpaceDto {\n  @MinLength(2)\n  @IsString()\n  name: string;\n  @Matches(/^[a-zA-Z0-9][a-zA-Z0-9_-]*$/)\n  slug: string;\n}\n",
                ),
                (
                    "src/space/dto/space-id.dto.ts",
                    "export class SpaceIdDto {\n  @IsUUID()\n  spaceId: string;\n}\n",
                ),
                (
                    "src/group/group.controller.ts",
                    "import { Controller, Post, Body } from '@nestjs/common';\nimport { CreateGroupDto } from './dto/create-group.dto';\nimport { GroupIdDto } from './dto/group-id.dto';\n@Controller('groups')\nexport class GroupController {\n  @Post('create')\n  create(@Body() dto: CreateGroupDto) {}\n  @Post('info')\n  info(@Body() dto: GroupIdDto) {}\n}\n",
                ),
                (
                    "src/group/dto/create-group.dto.ts",
                    "export class CreateGroupDto {\n  @MinLength(2)\n  @IsString()\n  name: string;\n  @IsOptional()\n  @IsString()\n  description?: string;\n}\n",
                ),
                (
                    "src/group/dto/group-id.dto.ts",
                    "export class GroupIdDto {\n  @IsUUID()\n  groupId: string;\n}\n",
                ),
            ],
        );
        let w = crate::writescan::scan_writes(&d);
        let (l, why) = from_routes(&d, &w).unwrap();
        assert_eq!(
            l,
            [
                r#"  setup POST /api/spaces/create {"name":"{v}","slug":"{v}"}"#,
                "  keep space id",
                r#"  write POST /api/pages/create {"title":"{v}","spaceId":"{space}"}"#,
                "  sid json id",
                r#"  read POST /api/pages/info {"pageId":"{sid}"}"#,
            ],
            "{why}"
        );
        assert!(
            why.contains("in /api/spaces that a setup line makes"),
            "{why}"
        );
        // without the space's create, the page cannot be written: the groups are
        let _ = std::fs::remove_file(d.join("src/space/space.controller.ts"));
        let w = crate::writescan::scan_writes(&d);
        let (l, _) = from_routes(&d, &w).unwrap();
        assert_eq!(
            l[0],
            r#"  write POST /api/groups/create {"name":"{v}","description":"{v}"}"#
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 496 (tentative number): an OpenAPI 3.1 description whose writer sorted its keys
    /// (`openapi` after `components` and `info`), whose setup takes a token of the public
    /// properties and a nested user with an address and no user name, and whose collections
    /// rank by the README: the plan reads the token, makes the first user, signs in with the
    /// address, and writes dashboards.
    #[test]
    fn a_setup_token_from_the_public_properties() {
        let spec = r##"{
  "components" : {
    "schemas" : { }
  },
  "info" : { "title" : "app", "version" : "1" },
  "openapi" : "3.1.0",
  "paths" : {
    "/api/card" : { "post" : { "requestBody" : { "content" : { "application/json" : { "schema" : { "type" : "object", "properties" : { "name" : { "type" : "string" }, "display" : { "type" : "string" } }, "required" : [ "name", "display" ] } } } } } },
    "/api/card/{id}" : { "get" : { }, "put" : { }, "delete" : { } },
    "/api/dashboard" : { "post" : { "requestBody" : { "content" : { "application/json" : { "schema" : { "type" : "object", "properties" : { "name" : { "type" : "string", "minLength" : 1 }, "description" : { "anyOf" : [ { "type" : "string" }, { "type" : "null" } ] } }, "required" : [ "name" ] } } } } } },
    "/api/dashboard/{id}" : { "get" : { }, "put" : { }, "delete" : { } },
    "/api/dashboard/{id}/cards" : { "put" : { } },
    "/api/dashboard/{id}/copy" : { "post" : { } },
    "/api/user" : { "post" : { "requestBody" : { "content" : { "application/json" : { "schema" : { "type" : "object", "properties" : { "email" : { "type" : "string" } }, "required" : [ "email" ] } } } } } },
    "/api/user/{id}" : { "get" : { } },
    "/api/session" : { "post" : { "requestBody" : { "content" : { "application/json" : { "schema" : { "type" : "object", "properties" : { "username" : { "type" : "string" }, "password" : { "type" : "string" } }, "required" : [ "username", "password" ] } } } } } },
    "/api/session/properties" : { "get" : { "description" : "Get all properties and their values. These are the Settings that are readable by the current user, or are public if no user is logged in." } },
    "/api/setting" : { "get" : { "description" : "Get all Settings and their values. You must be a superuser." } },
    "/api/health" : { "get" : { } },
    "/api/setup" : { "post" : { "requestBody" : { "content" : { "application/json" : { "schema" : {
      "type" : "object",
      "properties" : {
        "prefs" : { "type" : "object", "properties" : { "site_locale" : { "anyOf" : [ { "type" : "string" }, { "type" : "null" } ] }, "site_name" : { "type" : "string", "minLength" : 1 } }, "required" : [ "site_name" ] },
        "token" : { "type" : "string", "minLength" : 1 },
        "user" : { "type" : "object", "properties" : { "email" : { "type" : "string" }, "first_name" : { "anyOf" : [ { "type" : "string" }, { "type" : "null" } ] }, "password" : { "type" : "string" } }, "required" : [ "email", "password" ] }
      },
      "required" : [ "token", "user", "prefs" ] } } } } } }
  },
  "security" : [ { "ApiKeyAuth" : [ ] } ],
  "servers" : [ { "url" : "http://localhost:3000" } ]
}"##;
        let d = tree(
            "setup-token",
            &[
                ("docs/api.json", spec),
                (
                    "README.md",
                    "# App\n\nAsk questions and learn from data.\n\n- Build interactive [dashboards](https://example.com/d) with filters.\n",
                ),
                (
                    "src/app/setup/settings.clj",
                    "(defsetting setup-token\n  \"A token used to create the first user.\"\n  :visibility :public)\n",
                ),
                (
                    "frontend/src/setup.ts",
                    "const token = settings.get(\"setup-token\");\n",
                ),
            ],
        );
        assert_eq!(openapi_files(&d), [d.join("docs/api.json")]);
        let m = "services:\n  - name: app\n    image: example/app:1\n    addr: 10.89.0.11\n    port: 3000\n    env:\n      MB_DB_TYPE: postgres\n";
        let g = generate(m, &d).unwrap();
        let want = [
            "  firstuser GET /api/session/properties",
            "  keep setup_token setup-token",
            "  firstuser GET /api/setting",
            r#"  firstuser POST /api/setup {"prefs":{"site_name":"hydo"},"token":"{setup_token}","user":{"email":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}}"#,
            r#"  login POST /api/session {"username":"hydo-drive@example.com","password":"Hydo-drive-pass-1"}"#,
            "  token auto",
            r#"  write POST /api/dashboard {"name":"{v}"}"#,
            "  read /api/dashboard/{sid}",
        ];
        for w in want {
            assert!(g.plan.contains(&format!("\n{w}\n")), "{w}\n{}", g.plan);
        }
        // the properties come first: their description says that they answer without a sign-in
        let at = |x: &str| g.plan.find(x).unwrap();
        assert!(at("GET /api/session/properties") < at("GET /api/setting"));
        assert!(at("GET /api/setting") < at("firstuser POST /api/setup"));
        assert!(
            g.said.iter().any(|l| l.contains(
                "with the token named setup-token in the repository's code, read from GET /api/session/properties, else GET /api/setting"
            )),
            "{:?}",
            g.said
        );
        hydo_drive_parses(&g.plan);
        // a description whose answer names the field needs no guess
        let named = spec.replace(
            r#""/api/setting" : { "get" : { "description" : "Get all Settings and their values. You must be a superuser." } },"#,
            r#""/api/setup/status" : { "get" : { "responses" : { "200" : { "content" : { "application/json" : { "schema" : { "type" : "object", "properties" : { "setup_token" : { "type" : "string" } } } } } } } } },"#,
        );
        let spec: Value = serde_json::from_str(&named).unwrap();
        let (lines, _, how) = token_source(&d, &spec, "/api/setup", "token").unwrap();
        assert_eq!(
            lines[..2],
            [
                "  firstuser GET /api/setup/status",
                "  keep setup_token setup_token"
            ]
        );
        assert!(how.starts_with("that the description names"), "{how}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 496 (tentative number): `hydo build --check` names a service whose entrypoint
    /// switches from root to another user, and its data folders get that user's numbers.
    #[test]
    fn a_service_that_switches_users_owns_its_data_folders() {
        let y = "format: 1\nname: x\nservices:\n  - name: app\n    image_ref: \"a\"\n    mounts:\n      - {src: /data/vol/x, dst: /x}\n  - name: db\n    image_ref: \"postgres:16\"\n    mounts:\n      - {src: /etc/hosts, dst: /etc/hosts}\n      - {tmpfs: true, dst: /run, copy_up: true}\n      - {src: /data/vol/bind-pg_data, dst: /var/lib/postgresql/data}\n      - {src: /data/vol/anon-db-x, dst: /x, copy_up: true}\n      - {src: /data/vol/y, dst: /y, owner: user}\n";
        let check = "hydo-build: hydo/hydo.yaml OK (2 services, 0 invariants, 20 workload steps)\nhydo-build: warning: services: db: starts as root, and its entrypoint /usr/local/bin/docker-entrypoint.sh switches to the user postgres (999:999) with gosu (line 351): its folders on the data disk (/var/lib/postgresql/data, /x) start empty and owned by root, which that user cannot write unless the script gives them to it. Give them to the user, as a person's chown of a bind folder does before the first start: `owner: \"999:999\"` on each of these mounts\n";
        let (t, said) = owner_from_switch(y, check).unwrap();
        assert_eq!(
            t,
            y.replace(
                "      - {src: /data/vol/bind-pg_data, dst: /var/lib/postgresql/data}\n      - {src: /data/vol/anon-db-x, dst: /x, copy_up: true}\n",
                "      - {src: /data/vol/bind-pg_data, dst: /var/lib/postgresql/data, owner: \"999:999\"}   # hydo onboard --auto: its entrypoint switches to the user postgres\n      - {src: /data/vol/anon-db-x, dst: /x, copy_up: true, owner: \"999:999\"}   # hydo onboard --auto: its entrypoint switches to the user postgres\n"
            )
        );
        assert_eq!(
            said,
            ["db: its entrypoint switches from root to the user postgres, so its 2 folders on the data disk belong to 999:999 while empty (owner: in hydo/hydo.yaml)"]
        );
        let v =
            hydo_manifest::yaml::parse_yaml(&t, "hydo.yaml").unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            v["services"][1]["mounts"][2]["owner"],
            serde_json::json!("999:999")
        );
        // the app's mount stays, and a second pass adds nothing
        assert!(t.contains("      - {src: /data/vol/x, dst: /x}\n"));
        assert!(owner_from_switch(&t, check).is_none());
        assert!(owner_from_switch(y, "hydo-build: hydo/hydo.yaml OK\n").is_none());
    }

    /// Milestone 558 (tentative number): `hydo build --check`'s warning of a start through
    /// systemctl gives the service `pid_namespace: true`, once.
    #[test]
    fn a_start_through_systemctl_gets_a_pid_namespace() {
        let y = "format: 1\nname: x\n\nservices:\n  - name: qlo\n    image: {x86_64: images/q.tar}\n    port: 80\n  - name: db\n    image: {x86_64: images/d.tar}\n";
        let check = "hydo-build: warning: services: qlo: its entrypoint script /usr/local/bin/qloapps_entrypoint.sh starts its daemons through systemctl (line 4: `service mysql start`): systemctl starts nothing ...\n";
        let (t, said) = pid_namespace_from_check(y, check).unwrap();
        assert!(t.contains("  - name: qlo\n    pid_namespace: true   # hydo onboard --auto: its start runs `service mysql start`"), "{t}");
        assert!(
            !t[t.find("- name: db").unwrap()..].contains("pid_namespace"),
            "{t}"
        );
        assert_eq!(said.len(), 1);
        assert!(
            said[0].starts_with("qlo: its start runs `service mysql start`"),
            "{}",
            said[0]
        );
        assert!(pid_namespace_from_check(&t, check).is_none());
        assert!(pid_namespace_from_check(y, "hydo-build: hydo/hydo.yaml OK\n").is_none());
    }

    /// Milestone 503 (tentative number): an empty value that a program refuses at its start. A
    /// flag that is no secret is left out, so the program takes its own default; a secret whose
    /// refusal names a length on the next lines (a zod error) gets a test secret of that length.
    #[test]
    fn milestone_503_an_empty_value_that_the_program_refuses() {
        let dir = std::env::temp_dir().join(format!("hydo-empty-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let m = "format: 1\nname: x\nservices:\n  - name: app\n    image_ref: \"x:1\"\n    env:\n      FEATURE_ENABLED: \"\"\n      SMTP_HOST: \"\"\n      SECRET_PASSWORD: \"\"\n";
        std::fs::write(
            dir.join("logs/app.log"),
            "starting\nError: Could not parse key \"FEATURE_ENABLED\": Invalid boolean value: \"\" (Must be one of \"true\", \"false\")\n    at parseBoolean (env.ts:315:8)\n",
        )
        .unwrap();
        let (t, what) = empty_from_logs(m, &dir).unwrap();
        assert!(t.contains("      # FEATURE_ENABLED: hydo onboard --auto: app refused the empty value at its start"), "{t}");
        assert!(t.contains("      SMTP_HOST: \"\""), "{t}");
        assert!(what.contains("FEATURE_ENABLED is left out"), "{what}");
        assert_eq!(services(&t).unwrap()[0].env.len(), 2, "{t}");
        // the service's log has only the restarts' traces; the first start's error is in the
        // guest's output stream
        std::fs::write(
            dir.join("logs/app.log"),
            "Error: An error occurred while loading instrumentation hook: Invalid environment variables\n    at <unknown> (.next/server/chunks/x.js:1:114744)\n",
        )
        .unwrap();
        let rec = serde_json::json!({"data": "Invalid environment variables: [\n  {\n    origin: 'string',\n    code: 'too_small',\n    minimum: 32,\n    path: [ 'SECRET_PASSWORD' ],\n    message: 'Too small: expected string to have >=32 characters'\n  }\n]\n", "op": "read"});
        std::fs::write(
            dir.join("one.log"),
            format!("boot\nHYDO-AG 340 a4610d69 {rec}\n"),
        )
        .unwrap();
        let (t2, what) = empty_from_logs(&t, &dir).unwrap();
        let v = services(&t2).unwrap()[0]
            .env
            .iter()
            .find(|(k, _)| k == "SECRET_PASSWORD")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert!(v.len() >= 32, "{v} {what}");
        // a log that names an empty value without a refusal changes nothing
        std::fs::write(dir.join("logs/app.log"), "SMTP_HOST is not used\n").unwrap();
        assert!(empty_from_logs(&t2, &dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 543 (tentative number): a repair of an empty value that one service refused
    /// reaches every service whose env: has the same key with the same empty value, as one
    /// Compose variable gives them all; a service with its own value keeps it.
    #[test]
    fn milestone_543_a_repaired_value_reaches_every_service_with_the_key() {
        let dir = std::env::temp_dir().join(format!("hydo-alike-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let m = "format: 1\nname: x\nservices:\n  - name: boot\n    image_ref: \"x:1\"\n    env:\n      APP_TOKEN: \"\"\n  - name: api\n    image_ref: \"x:1\"\n    env:\n      APP_TOKEN: \"\"\n  - name: own\n    image_ref: \"x:1\"\n    env:\n      APP_TOKEN: \"mine\"\n";
        std::fs::write(
            dir.join("logs/boot.log"),
            "Error: APP_TOKEN is required and must not be empty\n",
        )
        .unwrap();
        let (t, what) = empty_from_logs(m, &dir).unwrap();
        let s = services(&t).unwrap();
        let v = |i: usize| {
            s[i].env
                .iter()
                .find(|(k, _)| k == "APP_TOKEN")
                .unwrap()
                .1
                .clone()
        };
        assert!(!v(0).is_empty() && v(0) == v(1), "{t}");
        assert_eq!(v(2), "mine", "{t}");
        assert!(
            what.contains("and the same in api (one value per variable)"),
            "{what}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 503 (tentative number): a NestJS app with URI versions whose sign-up takes no
    /// password and answers an access token, which its sign-in takes; its accounts' controller
    /// has an old spelling of its path, a nullable field and a currency.
    #[test]
    fn milestone_503_a_token_account_in_a_versioned_nest_app() {
        let d = tree(
            "token-account-nest",
            &[
                (
                    "src/main.ts",
                    "import { NestFactory } from '@nestjs/core';\nasync function bootstrap() {\n  const app = await NestFactory.create(AppModule);\n  app.enableVersioning({\n    defaultVersion: '1',\n    type: VersioningType.URI\n  });\n  app.setGlobalPrefix('api');\n}\n",
                ),
                (
                    "src/user/user.controller.ts",
                    "import { Controller, Post, Body } from '@nestjs/common';\nimport { CreateUserDto } from './create-user.dto';\n@Controller('user')\nexport class UserController {\n  @Post()\n  @Throttle({\n    default: {\n      limit: 5,\n      ttl: 3600\n    }\n  })\n  @UseGuards(CustomThrottlerGuard)\n  public async signupUser(@Body() data: CreateUserDto): Promise<UserItem> {\n    return 1;\n  }\n}\n",
                ),
                (
                    "src/user/create-user.dto.ts",
                    "export class CreateUserDto {\n  @IsOptional()\n  @IsString()\n  languageCode?: string;\n}\n",
                ),
                (
                    "src/auth/auth.controller.ts",
                    "import { Controller, Post, Get, Body, Version, VERSION_NEUTRAL } from '@nestjs/common';\nimport { AccessTokenLoginDto } from './access-token-login.dto';\n@Controller('auth')\nexport class AuthController {\n  @Post('anonymous')\n  @UseGuards(CustomThrottlerGuard)\n  public async accessTokenLogin(\n    @Body() body: AccessTokenLoginDto\n  ): Promise<OAuthResponse> {\n    return 1;\n  }\n\n  @Post('oidc/callback')\n  @Version(VERSION_NEUTRAL)\n  public async oidcCallback(@Body() body: CallbackDto) {}\n}\n",
                ),
                (
                    "src/auth/access-token-login.dto.ts",
                    "export class AccessTokenLoginDto {\n  @IsString()\n  accessToken: string;\n}\n",
                ),
                (
                    "src/account/accounts.controller.ts",
                    "import { Controller, Post, Get, Body, Param } from '@nestjs/common';\nimport { CreateAccountDto } from './create-account.dto';\n@Controller([\n  'accounts',\n  /** @deprecated */\n  'account'\n])\nexport class AccountsController {\n  @Get(':id')\n  public async getAccountById(@Param('id') id: string) {}\n\n  @HasPermission(permissions.createAccount)\n  @Post()\n  @UseInterceptors(RedactValuesInResponseInterceptor)\n  public async createAccount(\n    @Body() data: CreateAccountDto,\n    @Impersonation() { userId }: ImpersonationContext\n  ): Promise<AccountModel> {}\n\n  @Delete(':id')\n  public async deleteAccount(@Param('id') id: string) {}\n}\n",
                ),
                (
                    "src/account/create-account.dto.ts",
                    "export class CreateAccountDto {\n  @IsNumber()\n  @IsOptional()\n  balance?: number;\n\n  @IsCurrencyCode()\n  currency: string;\n\n  @IsString()\n  name: string;\n\n  @IsString()\n  @ValidateIf((_object, value) => value !== null)\n  platformId: string | null;\n}\n",
                ),
            ],
        );
        let w = crate::writescan::scan_writes(&d);
        let paths: Vec<(String, String, String)> = w
            .routes
            .iter()
            .map(|r| (r.method.clone(), r.path.clone(), r.handler.clone()))
            .collect();
        for want in [
            ("POST", "/api/v1/user", "signupUser"),
            ("POST", "/api/v1/auth/anonymous", "accessTokenLogin"),
            ("POST", "/api/auth/oidc/callback", "oidcCallback"),
            ("POST", "/api/v1/accounts", "createAccount"),
            ("DELETE", "/api/v1/accounts/:id", "deleteAccount"),
        ] {
            assert!(
                paths
                    .iter()
                    .any(|(m, p, h)| (m.as_str(), p.as_str(), h.as_str()) == want),
                "{want:?} {paths:?}"
            );
        }
        let (lines, how, sure) = first_user_signin(&d, None, &w).unwrap();
        assert!(sure, "{how}");
        assert_eq!(
            lines[1..],
            [
                "  firstuser POST /api/v1/user {}",
                "  keep accesstoken accessToken",
                r#"  login POST /api/v1/auth/anonymous {"accessToken":"{accesstoken}"}"#,
                "  token auto",
            ],
            "{how}"
        );
        let (l, why) = from_routes(&d, &w).unwrap();
        assert_eq!(
            l,
            [
                r#"  write POST /api/v1/accounts {"currency":"USD","name":"{v}","platformId":null}"#,
                "  sid json id",
                "  read /api/v1/accounts/{sid}",
            ],
            "{why}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 503 (tentative number): an OpenAPI description in the code's `@swagger`
    /// comments, with the server's path and the security of its swagger-jsdoc definition. Its
    /// sign-in is named by its summary, answers its token in `item`, and asks first for a step
    /// with a pending token, whose other field a `GET` gives; its items are wrapped in `item`.
    #[test]
    fn milestone_503_a_description_in_swagger_comments() {
        let d = tree(
            "jsdoc-spec",
            &[
                (
                    "server/config/swagger.js",
                    "module.exports = {\n  definition: {\n    openapi: '3.0.0',\n    servers: [\n      {\n        url: '/api',\n      },\n    ],\n    components: { securitySchemes: { bearerAuth: { type: 'http', scheme: 'bearer' } } },\n    security: [{ bearerAuth: [] }],\n  },\n  apis: ['./api/controllers/**/*.js'],\n};\n",
                ),
                (
                    "server/api/controllers/access-tokens/create.js",
                    "/**\n * @swagger\n * /access-tokens:\n *   post:\n *     summary: User login\n *     operationId: createAccessToken\n *     requestBody:\n *       content:\n *         application/json:\n *           schema:\n *             type: object\n *             required: [emailOrUsername, password]\n *             properties:\n *               emailOrUsername:\n *                 type: string\n *               password:\n *                 type: string\n *     responses:\n *       200:\n *         content:\n *           application/json:\n *             schema:\n *               type: object\n *               properties:\n *                 item:\n *                   type: string\n *                   description: Access token for API authentication\n *     security: []\n */\nmodule.exports = {};\n",
                ),
                (
                    "server/api/controllers/access-tokens/steps.js",
                    "/**\n * @swagger\n * /access-tokens/accept-terms:\n *   post:\n *     summary: Accept terms\n *     requestBody:\n *       content:\n *         application/json:\n *           schema:\n *             type: object\n *             required: [pendingToken, signature]\n *             properties:\n *               pendingToken:\n *                 type: string\n *               signature:\n *                 type: string\n *     responses:\n *       200:\n *         description: ok\n * /access-tokens/revoke-pending-token:\n *   post:\n *     requestBody:\n *       content:\n *         application/json:\n *           schema:\n *             type: object\n *             required: [pendingToken]\n *             properties:\n *               pendingToken:\n *                 type: string\n *     responses:\n *       200:\n *         description: ok\n * /access-tokens/verify-totp:\n *   post:\n *     requestBody:\n *       content:\n *         application/json:\n *           schema:\n *             type: object\n *             required: [pendingToken, totpCode]\n *             properties:\n *               pendingToken:\n *                 type: string\n *               totpCode:\n *                 type: string\n *     responses:\n *       200:\n *         description: ok\n */\n",
                ),
                (
                    "server/api/controllers/terms/show.js",
                    "/**\n * @swagger\n * /terms:\n *   get:\n *     responses:\n *       200:\n *         content:\n *           application/json:\n *             schema:\n *               type: object\n *               properties:\n *                 item:\n *                   type: object\n *                   properties:\n *                     signature:\n *                       type: string\n */\n",
                ),
                (
                    "server/api/controllers/projects/create.js",
                    "/**\n * @swagger\n * /projects:\n *   post:\n *     requestBody:\n *       content:\n *         application/json:\n *           schema:\n *             type: object\n *             required: [name]\n *             properties:\n *               name:\n *                 type: string\n *     responses:\n *       200:\n *         content:\n *           application/json:\n *             schema:\n *               type: object\n *               properties:\n *                 item:\n *                   $ref: '#/components/schemas/Project'\n * /projects/{id}:\n *   get:\n *     parameters:\n *       - name: id\n *         in: path\n *         required: true\n *     responses:\n *       200:\n *         description: ok\n */\n",
                ),
                (
                    "server/api/models/Project.js",
                    "/**\n * @swagger\n * components:\n *   schemas:\n *     Project:\n *       type: object\n *       properties:\n *         id:\n *           type: string\n *         name:\n *           type: string\n */\n",
                ),
            ],
        );
        let spec = jsdoc_spec(&d).unwrap();
        assert_eq!(spec["servers"][0]["url"], "/api", "{spec}");
        assert!(spec.get("security").is_some(), "{spec}");
        let (l, _) = from_openapi_for(&spec, &MainHints::default()).unwrap();
        assert!(l.contains(&"  sid json item.id".to_string()), "{l:?}");
        assert!(openapi_secured(&spec, &l), "{l:?}");
        let (sign, how, sure) = signin_lines(Some(&spec), None, "hydo-drive", "pw-1");
        assert!(sure, "{how}");
        let login = r#"/api/access-tokens {"emailOrUsername":"hydo-drive","password":"pw-1"}"#;
        assert_eq!(
            sign,
            [
                format!("  firstuser POST {login}"),
                "  keep pendingtoken pendingToken".into(),
                "  firstuser GET /api/terms".into(),
                "  keep signature item.signature".into(),
                r#"  firstuser POST /api/access-tokens/accept-terms {"pendingToken":"{pendingtoken}","signature":"{signature}"}"#.into(),
                format!("  login POST {login}"),
                "  token json item".into(),
            ],
            "{how}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 505 (tentative number): a Flask app whose blueprints take their prefixes where
    /// they are registered, through a package that imports them again, with Flask's converters,
    /// rules without a first slash, routes under an `if`, and marshmallow schemas. The first user
    /// comes from the onboarding route, not from the sign-up that a setting may turn off, and the
    /// sign-in is the route whose handler says so.
    #[test]
    fn milestone_505_a_flask_app_with_registered_blueprints() {
        let d = tree(
            "flask-blueprints",
            &[
                (
                    "backend/app/api/register.py",
                    "from flask import Blueprint\nfrom app.config import app\nimport app.controller as api\n\napiv1 = Blueprint(\"api\", __name__)\napiv1.register_blueprint(api.auth, url_prefix=\"/auth\")\napiv1.register_blueprint(api.onboarding, url_prefix=\"/onboarding\")\napiv1.register_blueprint(api.shelf, url_prefix=\"/shelf\")\napp.register_blueprint(apiv1, url_prefix=\"/api\")\n",
                ),
                ("backend/app/controller/__init__.py", "from .auth import *\nfrom .onboarding import *\nfrom .shelf import *\n"),
                ("backend/app/controller/auth/__init__.py", "from .auth_controller import auth\n"),
                (
                    "backend/app/controller/auth/auth_controller.py",
                    "from flask import Blueprint\nfrom app.helpers import validate_args\nfrom .schemas import Login, Signup\n\nauth = Blueprint(\"auth\", __name__)\n\nif not DISABLE_PASSWORD_LOGIN:\n\n    @auth.route(\"\", methods=[\"POST\"])\n    @validate_args(Login)\n    def login(args):\n        return {}\n\nif OPEN_REGISTRATION:\n\n    @auth.route(\"signup\", methods=[\"POST\"])\n    @validate_args(Signup)\n    def signup(args):\n        return {}\n",
                ),
                (
                    "backend/app/controller/auth/schemas.py",
                    "from marshmallow import fields, Schema\n\nclass Login(Schema):\n    username = fields.String(required=True, validate=lambda a: a)\n    password = fields.String(required=True, load_only=True)\n    device = fields.String(required=False)\n\nclass Signup(Schema):\n    username = fields.String(required=True)\n    email = fields.Email(required=True)\n    password = fields.String(required=True)\n",
                ),
                ("backend/app/controller/onboarding/__init__.py", "from .onboarding_controller import onboarding\n"),
                (
                    "backend/app/controller/onboarding/onboarding_controller.py",
                    "from flask import Blueprint\nfrom app.helpers import validate_args\nfrom .schemas import OnboardSchema\n\nonboarding = Blueprint(\"onboarding\", __name__)\n\n@onboarding.route(\"\", methods=[\"POST\"])\n@validate_args(OnboardSchema)\ndef onboard(args):\n    return {}\n",
                ),
                (
                    "backend/app/controller/onboarding/schemas.py",
                    "from marshmallow import fields, Schema\n\nclass OnboardSchema(Schema):\n    name = fields.String(required=True)\n    username = fields.String(required=True)\n    password = fields.String(required=True, load_only=True)\n",
                ),
                ("backend/app/controller/shelf/__init__.py", "from .shelf_controller import shelf\n"),
                (
                    "backend/app/controller/shelf/shelf_controller.py",
                    "from flask import Blueprint\nfrom app.helpers import validate_args\nfrom .schemas import AddShelf\n\nshelf = Blueprint(\"shelf\", __name__)\n\n@shelf.route(\"\", methods=[\"POST\"])\n@validate_args(AddShelf)\ndef addShelf(args):\n    return {}\n\n@shelf.route(\"/<int:id>\", methods=[\"GET\"])\ndef getShelf(id):\n    return {}\n\n@shelf.route(\"/<int:id>/add-book\", methods=[\"POST\"])\ndef addBook(id):\n    return {}\n",
                ),
                (
                    "backend/app/controller/shelf/schemas.py",
                    "from marshmallow import fields, Schema, EXCLUDE\n\nclass AddShelf(Schema):\n    class Meta:\n        unknown = EXCLUDE\n\n    name = fields.String(required=True)\n    description = fields.String()\n",
                ),
            ],
        );
        let w = crate::writescan::scan_writes(&d);
        let paths: Vec<String> = w
            .routes
            .iter()
            .map(|r| format!("{} {}", r.method, r.path))
            .collect();
        for want in [
            "POST /api/auth",
            "POST /api/auth/signup",
            "POST /api/onboarding",
            "POST /api/shelf",
            "POST /api/shelf/{id}/add-book",
        ] {
            assert!(paths.iter().any(|p| p == want), "{want}: {paths:?}");
        }
        let (lines, how, sure) = first_user_signin(&d, None, &w).unwrap();
        assert!(sure, "{how}");
        assert_eq!(
            lines[1..],
            [
                r#"  firstuser POST /api/onboarding {"name":"hydodrive","username":"hydodrive","password":"Hydo-drive-pass-1"}"#,
                r#"  login POST /api/auth {"username":"hydodrive","password":"Hydo-drive-pass-1"}"#,
                "  token auto",
            ],
            "{how}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 505 (tentative number): a secret that a program lists under a line of refusal
    /// in color (`Missing environment variables:`, then `JWT_SECRET: undefined`), and
    /// PostgreSQL 18's refusal of the Compose file's volume at its older data folder.
    #[test]
    fn milestone_505_a_listed_missing_secret_and_postgresql_18() {
        let dir = std::env::temp_dir().join(format!("hydo-listed-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let m = "format: 1\nname: x\nservices:\n  - name: server\n    image_ref: \"x:1\"\n    env:\n      DB_FILENAME: \"/var/lib/x/data.sqlite\"\n  - name: db\n    image_ref: \"postgres:latest\"\n    env:\n      POSTGRES_USER: \"x\"\n";
        std::fs::write(
            dir.join("logs/server.log"),
            "> x start\n\u{1b}[37m================================\u{1b}[0m\n \u{1b}[33mMissing\u{1b}[0m environment variables:\n    \u{1b}[34mJWT_SECRET\u{1b}[0m: undefined\n\u{1b}[37m================================\u{1b}[0m\n\u{1b}[33m\n Exiting with error code 1\u{1b}[0m\n",
        )
        .unwrap();
        let (t, what) = secret_from_logs(m, &dir).unwrap();
        assert!(
            what.contains("server needs JWT_SECRET at its start"),
            "{what}"
        );
        let s = services(&t).unwrap();
        assert!(
            s[0].env
                .iter()
                .any(|(k, v)| k == "JWT_SECRET" && v.len() == 64),
            "{t}"
        );
        assert_eq!(
            log_end(&dir, "server").unwrap(),
            "Missing environment variables: | JWT_SECRET: undefined | Exiting with error code 1"
        );
        std::fs::write(
            dir.join("logs/db.log"),
            "Error: in 18+, these Docker images are configured to store database data in a\n       format which is compatible with \"pg_ctlcluster\"\n       Counter to that, there appears to be PostgreSQL data in:\n         /var/lib/postgresql/data (unused mount/volume)\n",
        )
        .unwrap();
        let (t2, what) = pgdata_from_logs(&t, &dir).unwrap();
        assert!(what.contains("PGDATA: /var/lib/postgresql/data"), "{what}");
        let s = services(&t2).unwrap();
        assert!(
            s[1].env
                .iter()
                .any(|(k, v)| k == "PGDATA" && v == "/var/lib/postgresql/data"),
            "{t2}"
        );
        assert!(pgdata_from_logs(&t2, &dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 540 (tentative number): the resources that a failed run's plan lines name, with
    /// the app's answer and without the advice for a person.
    #[test]
    fn a_refused_resource_is_named_with_the_apps_answer() {
        let lines = vec![
            "hydo-drive: plan: resource r0 (10.89.0.11:3000): the write failed: POST /api/v2/links/report: 400 {\"error\":\"Request is not allowed.\"}; the guessed `write`, `sid` or `read` line of hydo/workload/helper_drive.conf needs a person (the whole output: logs/command.first_drive_init.log in the run directory)".to_string(),
            "hydo-drive: plan: resource r0 (10.89.0.11:3000): the write failed: POST /api/v2/links/report: 400".to_string(),
            "hydo-drive: plan: resource r1 (10.89.0.12:3000): no sign-in worked: firstuser POST /auth/register answered 404: <!DOCTYPE html>".to_string(),
            "hydo-drive: plan: resource r2: setup POST /api/x answered 422: {}; fix its `setup` line in hydo/workload/helper_drive.conf".to_string(),
            "hydo-drive: something else".to_string(),
            "hydo-drive: plan: resource r3 (10.89.0.13:80): the write failed: POST /x: 400 {\\\"error\\\":\\\"no\\\"}; the guessed `write`".to_string(),
        ];
        let r = refused_resources(&lines);
        assert_eq!(
            r,
            vec![
                (
                    "r0".to_string(),
                    "the write failed: POST /api/v2/links/report: 400 {\"error\":\"Request is not allowed.\"}".to_string()
                ),
                (
                    "r1".to_string(),
                    "no sign-in worked: firstuser POST /auth/register answered 404: <!DOCTYPE html>".to_string()
                ),
                ("r2".to_string(), "setup POST /api/x answered 422: {}".to_string()),
                (
                    "r3".to_string(),
                    "the write failed: POST /x: 400 {\"error\":\"no\"}".to_string()
                ),
            ]
        );
    }

    /// Milestone 540 (tentative number): a refused resource stays in the plan as comments after
    /// the app's answer; the other resources stay as they are.
    #[test]
    fn a_refused_resource_is_left_out_as_comments() {
        let plan = "settle 60\nresource r0 http 10.89.0.11:3000\n  service app\n  write POST /items {\"name\":\"{v}\"}\n  read /items/{sid}\n  guess\nresource r1 redis 10.89.0.12:6379\n  service cache\n";
        let t = leave_out(plan, "r0", "the write failed: POST /items: 403").unwrap();
        assert_eq!(
            t,
            "settle 60\n# hydo onboard --auto left this resource out: in the run without faults the app refused it (the write failed: POST /items: 403). Fix the line that the answer names, take the # signs away, and run `hydo onboard --auto` again\n# resource r0 http 10.89.0.11:3000\n#   service app\n#   write POST /items {\"name\":\"{v}\"}\n#   read /items/{sid}\n#   guess\nresource r1 redis 10.89.0.12:6379\n  service cache\n"
        );
        assert!(plan_has_resource(&t));
        let t2 = leave_out(&t, "r1", "no answer").unwrap();
        assert!(!plan_has_resource(&t2));
        assert!(leave_out(&t2, "r1", "again").is_none());
    }

    /// Milestone 540 (tentative number): a folder without a resource loses hydo-drive's commands
    /// and its check of the writes. Without hydo-sql it loses the `test:` block too, and its
    /// description says that the runs check the services only; with hydo-sql those stay.
    #[test]
    fn a_folder_without_a_resource_runs_without_the_drive() {
        let yaml = format!(
            "format: 1\nname: x\ndescription: \"imported from compose.yml (1 services); {DESC_DRIVE}\"\nservices:\n  - name: app\n    port: 3000\n    addr: 10.89.0.11\n    ready: \"hydo-drive ready http 10.89.0.11:3000\"   # hydo-drive's probe of its protocol\nworkload:\n  steps: 20\n  timeout: 300\n\ntest:   # the commands of workload/ (hydo-drive, hydo-sql): two writers a round\n  parallel: 2\n  per_round: 2\n  round_ms: 300\n  command_timeout: 120\n  first_records: true   # kept names\nerrors: true   # the services' ERROR lines\nchecks:\n{DRIVE_CHECK_ITEM}"
        );
        let mut have: Vec<(String, String)> =
            drive_files(&PlanOps::of(""), false).into_iter().collect();
        have.push(("workload/helper_drive.conf".into(), "settle 60\n".into()));
        let (t, gone, left) = without_drive(&yaml, &have);
        assert!(!left);
        assert_eq!(
            gone,
            vec![
                "workload/first_drive_init".to_string(),
                "workload/parallel_driver_drive_write".to_string(),
                "checks/eventually_drive_serves".to_string(),
            ]
        );
        assert_eq!(
            t,
            format!("format: 1\nname: x\ndescription: \"imported from compose.yml (1 services); {DESC_NONE}\"\nservices:\n  - name: app\n    port: 3000\n    addr: 10.89.0.11\n    ready: \"hydo-drive ready http 10.89.0.11:3000\"   # hydo-drive's probe of its protocol\nworkload:\n{NO_WORKLOAD_RUN}\n  steps: 20\n  timeout: 300\n\nerrors: true   # the services' ERROR lines\ninvariants:   # hydo onboard --auto: no workload writes yet\n  - id: services_answer\n    msg: every service with a port answers on it after the faults end\n    type: eventually\n    cmd: \"f=0; /bin/busybox nc -z -w 2 10.89.0.11 3000 || {{ echo '{SILENT_PORT}app 3000 (10.89.0.11:3000)'; f=1; }}; exit $f\"\n    after: heal\n    within: 180\n")
        );
        // with hydo-sql's commands the test block stays, and the description names them
        have.push((
            "workload/parallel_driver_sql_set_add".into(),
            "#!/bin/sh\nexec hydo-sql set add\n".into(),
        ));
        let (t, gone, left) = without_drive(&yaml, &have);
        assert!(left);
        assert_eq!(gone.len(), 3);
        assert!(t.contains("test:   # the commands"), "{t}");
        assert!(t.contains(DESC_SQL), "{t}");
        assert!(!t.contains("history: drive"), "{t}");
        assert!(!t.contains("checks:"), "{t}");
        assert!(!t.contains("run:"), "{t}");
        assert!(!t.contains("invariants:"), "{t}");
    }

    /// Milestone 551 (tentative number): a file server whose README shows its API only as curl
    /// commands (Dufs's, bug campaign X): no OpenAPI description, no route of the scan. The plan
    /// uploads each item with the README's `curl -T` and reads it back with a GET of its path.
    #[test]
    fn a_write_that_the_readme_shows_as_curl() {
        let d = tree(
            "docs-curl",
            &[
                (
                    "README.md",
                    "# files\n\n## API\n\nUpload a file\n\n```sh\ncurl -T path-to-file http://127.0.0.1:5000/new-path/path-to-file\n```\n\nDownload a file\n```sh\ncurl http://127.0.0.1:5000/path-to-file\n```\n",
                ),
                ("src/main.rs", "fn main() {}\n"),
            ],
        );
        let m = "format: 1\nname: files\nservices:\n  - name: files\n    image_ref: \"example/files:1\"\n    port: 5000\n    addr: 10.89.0.11\n    ready: \"nc -z -w 2 10.89.0.11 5000\"\n";
        let g = generate(m, &d).unwrap();
        assert!(
            g.plan.contains("resource r0 http 10.89.0.11:5000\n  service files\n  write PUT /new-path/{id} {\"item\":\"{v}\"}\n  sid client\n  read /new-path/{id}\n  expect {v}\n"),
            "{}",
            g.plan
        );
        assert!(
            g.said.iter().any(|l| l.starts_with(
                "files: resource r0, the write PUT /new-path/path-to-file that the guide shows as a curl command (README.md:8)"
            )),
            "{:?}",
            g.said
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 551 (tentative number): a run whose workload writes only to the database
    /// (Easy!Appointments' with hydo-sql on MySQL, bug campaign X) says that no write went
    /// through the app's own API, and that the app's readiness check is a TCP connect; a plan
    /// that writes through the app, a folder without a workload, and a system of stores only
    /// say nothing of it.
    #[test]
    fn a_pass_without_a_write_through_the_apps_api() {
        let m = "format: 1\nname: x\nservices:\n  - name: easyappointments\n    image_ref: \"example/booking:1\"\n    port: 80\n    addr: 10.89.0.11\n    ready: \"nc -z -w 2 10.89.0.11 80\"\n  - name: mysql\n    image_ref: \"mysql:8.0\"\n    port: 3306\n    addr: 10.89.0.12\n";
        let plan = "settle 60\n# resource r0 http 10.89.0.11:80\n#   service easyappointments\n";
        let u = app_untested(m, plan, true).unwrap();
        assert!(
            u.starts_with("no write through the app's own API: the workload writes only to the database, through hydo-sql, so no request of the runs reached the code of easyappointments"),
            "{u}"
        );
        assert!(
            u.contains(
                "The readiness check of easyappointments is a TCP connect to its port (`nc -z`)"
            ),
            "{u}"
        );
        // a resource of the app's API, by its service or its address
        let through = "settle 60\nresource r0 http 10.89.0.11:80\n  service easyappointments\n";
        assert!(app_untested(m, through, true).is_none());
        let by_addr = "settle 60\nresource r0 http 10.89.0.11:80\n  write POST /x {}\n";
        assert!(app_untested(m, by_addr, false).is_none());
        // a store's resource beside the app
        let m2 = format!("{m}  - name: cache\n    image_ref: \"redis:7\"\n    port: 6379\n    addr: 10.89.0.13\n");
        let store = "settle 60\nresource r0 redis 10.89.0.13:6379\n  service cache\n";
        let u = app_untested(&m2, store, false).unwrap();
        assert!(
            u.contains("writes only to cache by its own protocol (redis)"),
            "{u}"
        );
        // no workload at all: Milestone 540's line says it
        assert!(app_untested(m, "settle 60\n", false).is_none());
        // the folder of such a run: hydo-sql's commands and SQL check, a plan whose app write is
        // a comment; a person's own command in the folder says nothing
        let d = tree(
            "untested-app",
            &[
                ("hydo.yaml", m),
                ("workload/helper_drive.conf", plan),
                ("workload/helper_sql.conf", "dialect mysql\n"),
                (
                    "workload/parallel_driver_sql_set_add",
                    "#!/bin/sh\nexec hydo-sql set add\n",
                ),
                (
                    "checks/final_sql_no_negative_balance.sql",
                    "SELECT id FROM hydo_accounts WHERE bal < 0\n",
                ),
            ],
        );
        assert!(untested(&d).is_some_and(|u| u.starts_with("no write through the app's own API")));
        std::fs::write(
            d.join("workload/parallel_driver_book"),
            "#!/bin/sh\nexec /bin/eac book\n",
        )
        .unwrap();
        assert!(untested(&d).is_none());
        let _ = std::fs::remove_dir_all(&d);
        // a system of stores only: the store is the app
        let stores = "format: 1\nname: x\nservices:\n  - name: cache\n    image_ref: \"redis:7\"\n    port: 6379\n    addr: 10.89.0.13\n";
        assert!(app_untested(stores, store, false).is_none());
    }

    /// Milestone 545 (tentative number): every folder that `--auto` writes asks each service's
    /// port after the faults end, and a port that does not answer is named. Hi Events's web
    /// service passed its readiness probe (`php-fpm-healthcheck`) and its plan wrote only to
    /// Redis, so a run without faults passed while nothing answered on its port 80.
    #[test]
    fn every_port_answers_and_a_silent_one_is_named() {
        let m = "format: 1\nname: x\nservices:\n  - name: all_in_one\n    port: 80\n    addr: 10.89.0.11\n    ready: \"php-fpm-healthcheck\"\n  - name: redis\n    port: 6379\n    addr: 10.89.0.12\n    ready: \"true\"\n  - name: migrate\n    job: true\n    port: 9000\n    addr: 10.89.0.13\n  - name: worker\n    addr: 10.89.0.14\nworkload:\n  steps: 20\ninvariants:\n  - id: todo\n    cmd: |\n      exit 2\n";
        let ready = vec![(
            "redis".to_string(),
            "hydo-drive ready redis 10.89.0.12:6379".to_string(),
        )];
        let out = rewrite(m, &ready, &[], 60, true, false, false);
        assert!(!out.contains("id: todo"), "{out}");
        let inv = format!(
            "invariants:   # hydo onboard --auto: each service with a port answers on it\n  - id: services_answer\n    msg: every service with a port answers on it after the faults end\n    type: eventually\n    cmd: \"f=0; /bin/busybox nc -z -w 2 10.89.0.11 80 || {{ echo '{SILENT_PORT}all_in_one 80 (10.89.0.11:80)'; f=1; }}; /bin/busybox nc -z -w 2 10.89.0.12 6379 || {{ echo '{SILENT_PORT}redis 6379 (10.89.0.12:6379)'; f=1; }}; exit $f\"\n    after: heal\n    within: 180\n"
        );
        assert!(out.ends_with(&inv), "{out}");
        assert_eq!(out.matches("invariants:").count(), 1, "{out}");
        // M540's step without a workload keeps the invariant that is there
        let (t, _, _) = without_drive(&out, &[]);
        assert_eq!(t.matches("id: services_answer").count(), 1, "{t}");
        // no service with an address and a port: no invariant
        assert_eq!(
            services_answer("services:\n  - name: a\n    port: 1\n", "x"),
            ""
        );
        // the verdict of the run without faults names the service and its port; a log that
        // shows the command itself names none
        let verdict = format!("VIOLATION [services_answer] not satisfied 180.02s after heal, deadline 180s (last check rc=1: {SILENT_PORT}all_in_one 80 (10.89.0.11:80))");
        let logs = format!("cmd: f=0; nc || {{ echo '{SILENT_PORT}redis 6379 (10.89.0.12:6379)'; f=1; }}\n{{\"out\":\"{SILENT_PORT}all_in_one 80 (10.89.0.11:80)\\nnot satisfied\"}}\n");
        assert_eq!(
            silent_ports(&format!("{verdict}\n{logs}")),
            ["all_in_one 80 (10.89.0.11:80)"]
        );
        assert!(silent_ports("VIOLATION writes").is_empty());
        // many folders on the read-only root: five, and one line that counts the rest
        let logs: String = (0..275)
            .map(|i| format!("chown: /app/backend/d{i}/f.php: Read-only file system\n"))
            .collect();
        let h = bounded_hints(read_only_hints(&logs));
        assert_eq!(h.len(), 6, "{h:?}");
        assert!(h[0].contains("/app/backend/d0 "), "{h:?}");
        assert!(
            h[5].starts_with("and 270 more folders") && h[5].contains("writable: overlay"),
            "{h:?}"
        );
        let six: Vec<String> = (0..6).map(|i| i.to_string()).collect();
        assert_eq!(bounded_hints(six.clone()), six);
    }

    /// Milestone 566 (tentative number): the retry tester's lines, the key that each comes from,
    /// and the check's claim.
    #[test]
    fn retry_lines_follow_the_key() {
        let top = std::env::temp_dir().join(format!("hydo-retries-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(top.join("src/api")).unwrap();
        let body = "resource r0 http 10.89.0.11:8071\n  service backend\n  write POST /api/v1/app/hydo/msg/ {\"eventType\":\"t\",\"eventId\":\"{id}\",\"payload\":{\"v\":\"{v}\"}}\n  sid client\n  read /api/v1/app/hydo/msg/{id}/\n# a comment between\nresource r1 http 10.89.0.12:80\n  write POST /items {\"name\":\"{v}\"}\n  sid json id\n  read /items/{sid}\nresource r2 http 10.89.0.13:80\n  write PUT /{id}.txt {\"v\":\"{v}\"}\n  read /{id}.txt\nresource r3 redis 10.89.0.14:6379\n  ack save\n";
        // no header in the code: the body's eventId is r0's key, r1 has none, r2 puts
        let (t, said) = with_retries(body, &top);
        assert!(
            t.contains(
                "  read /api/v1/app/hydo/msg/{id}/\n  # hydo onboard --auto: the retry tester"
            ),
            "{t}"
        );
        assert_eq!(t.matches("\n  retry 60 4").count(), 1, "{t}");
        assert!(!t.contains("idempotency header"), "{t}");
        assert!(t.contains("\n# a comment between\nresource r1"), "{t}");
        assert!(t.ends_with("  ack save\n"), "{t}");
        assert!(
            said[0].starts_with(
                "r0: retried with the same key after the faults (the key: the field eventId"
            ),
            "{said:?}"
        );
        assert!(
            said[0].ends_with("; a 409 to a retry says that the eventId exists)"),
            "{said:?}"
        );
        assert!(
            t.contains("\n  retry 60 4\n  dup 409                         # a second create of the same eventId answers 409\n"),
            "{t}"
        );
        assert!(
            said[1].starts_with("r1: not retried: its write carries no key"),
            "{said:?}"
        );
        assert_eq!(said.len(), 2, "{said:?}");
        // the plan parses with the lines (hydo-drive's parser reads them; here: the ops)
        assert!(PlanOps::of(&t).retries);
        assert!(!PlanOps::of(body).retries);
        // a header that the code reads (Django's META name) is every POST resource's key
        std::fs::write(
            top.join("src/api/middleware.py"),
            "if not request.headers.get('X-Idempotency-Key'):\n    pass\nkey = request.META.get('HTTP_X_IDEMPOTENCY_KEY')\n",
        )
        .unwrap();
        assert_eq!(
            idempotency_header(&top).as_deref(),
            Some("X-Idempotency-Key")
        );
        let (t, said) = with_retries(body, &top);
        assert_eq!(
            t.matches("\n  idempotency header X-Idempotency-Key\n  retry 60 4")
                .count(),
            2,
            "{t}"
        );
        assert!(said[1].starts_with("r1: retried with the same key after the faults (the key: the header X-Idempotency-Key"), "{said:?}");
        // a plan that has its retry lines keeps them as they are
        assert_eq!(with_retries(&t, &top).0, t);
        let _ = std::fs::remove_dir_all(&top);
        assert_eq!(
            body_key(r#"  write POST /x {"id":"{id}","v":"{v}"}"#).as_deref(),
            Some("id")
        );
        assert_eq!(body_key(r#"  write POST /x {"name":"{id}"}"#), None);
        // the check claims one effect per key, once
        let m = format!("x: 1\nchecks:\n{DRIVE_CHECK_ITEM}");
        let with = with_effects_claim(&m);
        assert!(with.ends_with("        effect: recorded\n      effects: at-most-one         # a retry with the same key makes no second effect (hydo-drive counts each item's effects)\n"), "{with}");
        assert_eq!(with_effects_claim(&with), with);
        assert_eq!(drive_check_item(false), DRIVE_CHECK_ITEM);
        // a kept folder that gets the drive's check gets the claim with a plan that retries
        let files = complete_drive(&t, "name: x\n", &[]);
        let yaml = &files.iter().find(|f| f.0 == "hydo.yaml").unwrap().1;
        assert!(yaml.contains("effects: at-most-one"), "{yaml}");
        // the default waits for the epoch 12
        assert_eq!(
            hydo_image::defaults(hydo_image::EPOCH, "x86_64").drive_retries,
            hydo_image::EPOCH >= 12
        );
    }
}

#[cfg(test)]
mod consistency_tests {
    use super::*;

    const SPEC: &str = r#"openapi: 3.0.0
paths:
  /api/notes:
    post:
      requestBody:
        content:
          application/json:
            schema: {type: object, properties: {title: {type: string}}}
      responses:
        "201":
          content:
            application/json:
              schema: {type: object, properties: {id: {type: string}, title: {type: string}}}
    get:
      responses: {"200": {description: all}}
  /api/notes/{id}:
    get:
      responses: {"200": {description: one}}
    put:
      parameters:
        - {in: header, name: If-Match, schema: {type: string}}
      responses: {"200": {description: ok}, "412": {description: changed}}
    delete:
      responses: {"204": {description: gone}}
"#;

    #[test]
    fn the_consistency_lines_from_an_openapi_description() {
        let top = std::env::temp_dir().join(format!("hydo-autogen-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(&top).unwrap();
        std::fs::write(top.join("openapi.yaml"), SPEC).unwrap();
        let body = "resource r0 http 10.89.0.11:3000\n  service app\n  write POST /api/notes {\"title\":\"{v}\"}\n  sid json id\n  read /api/notes/{sid}\n  list /api/notes\nresource r1 redis 10.89.0.12:6379\n";
        let (b, said) = with_consistency(body, &top);
        assert!(
            b.contains("  update PUT /api/notes/{sid} {\"title\":\"{v}\"}\n  delete DELETE /api/notes/{sid}\n  field title\n  version header ETag\nresource r1 redis"),
            "{b}"
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("r0: the consistency workload"),
            "{said:?}"
        );
        // the plan's resources, the command and the check
        assert_eq!(api_resources(&b), vec!["r0".to_string()]);
        let f = api_files(&b);
        assert_eq!(f[0].0, "workload/parallel_driver_api_r0");
        assert!(f[0].1.contains("exec hydo-drive api --resource r0\n"));
        let m = format!("name: x\nchecks:\n{DRIVE_CHECK_ITEM}errors: true\n");
        let m2 = with_api_checks(&m, &api_resources(&b));
        assert!(
            m2.contains(&format!(
                "{DRIVE_CHECK_ITEM}  - id: api.r0\n    type: api-consistency\n    history: api.r0 "
            )),
            "{m2}"
        );
        assert!(m2.ends_with("errors: true\n"), "{m2}");
        // twice is once
        assert_eq!(with_api_checks(&m2, &["r0".to_string()]), m2);
        // the check is a valid history check of the manifest
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn no_lines_without_an_update_or_a_delete() {
        let top = std::env::temp_dir().join(format!("hydo-autogen-api0-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(&top).unwrap();
        let body = "resource r0 http a:1\n  write POST /items {\"name\":\"{v}\"}\n  sid json id\n  read /items/{sid}\n";
        let (b, said) = with_consistency(body, &top);
        assert_eq!(b, body);
        assert!(said[0].contains("no consistency workload"), "{said:?}");
        assert!(api_files(&b).is_empty());
        // routes of the code: an update by PATCH, no delete, a field inside a nested object
        let rs = crate::writescan::scan_texts(&[(
            "server/app.js",
            "const express = require('express');\nconst app = express();\napp.post('/items', items.create);\napp.patch('/items/:id', items.update);\n",
        )])
        .routes;
        let o = route_item_ops(&rs, "/items/{sid}");
        assert_eq!(o.update.as_deref(), Some("PATCH"), "{rs:?}");
        assert!(!o.delete);
        assert_eq!(
            value_field("write POST /x {\"data\":{\"name\":\"{v}\"}}"),
            None
        );
        assert_eq!(
            value_field("write POST /x {\"kind\":1,\"name\":\"{v}\"}").as_deref(),
            Some("name")
        );
        let _ = std::fs::remove_dir_all(&top);
    }
}
