//! Promise mining (Milestone 560, tentative number; docs/design/promise-mining.md): hydo
//! proposes checks of what an app promises, from the app's own declarations, instead of a
//! person writing them.
//!
//! 1. `schema.rs` and `orm.rs` read the tables, columns, keys and constraints that the
//!    repository declares: SQL statements in `.sql` files and inside migration code of any
//!    language, Laravel migrations, Django models and SQLAlchemy models.
//! 2. `mine.rs` applies rules that know no domain to that model and to the code: a quantity in
//!    stock that the code compares, a parent's limit beside the rows that refer to it, a
//!    counter beside its maximum, a time range of a bookable resource, a single-choice flag, a
//!    setting that limits open rows, a file's size in its row, an idempotency record's lock.
//! 3. This module reads where the checks connect (hydo.yaml's services, `helper_sql.conf`) and
//!    writes each promise as a candidate of `hydo rules check` (`hydo/promises.yaml`) and as an
//!    `eventually_` check of `hydo/checks/`.
//!
//! `hydo rules propose [DIR]` prints them; `--write` writes them; `--drop` drops one for good.
//! `hydo onboard --auto` writes the promises of confidence medium and high with its plan.

pub mod fronts;
pub mod mine;
pub mod orm;
pub mod schema;

pub use crate::rules::sq;
use crate::rules::Candidate;
use mine::{Body, Env, Promise, Sql};
use schema::Schema;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Seconds a promise check may take to come true after the faults: a database that a fault
/// left recovering, a request that still ends.
pub const WITHIN: u64 = 120;

const CODE: &[&str] = &[
    "php", "js", "mjs", "cjs", "ts", "tsx", "py", "go", "rb", "java", "kt", "cs", "rs", "ex",
    "exs", "scala",
];
const SETTINGS: &[&str] = &[
    "yaml", "yml", "json", "neon", "ini", "toml", "env", "conf", "cfg", "xml",
];

/// A path's parts that mark a test, an example or documentation, not the app.
fn not_app(rel: &str) -> bool {
    let l = rel.to_lowercase();
    let parts: Vec<&str> = l.split('/').collect();
    let dirs = &parts[..parts.len().saturating_sub(1)];
    let name = parts.last().copied().unwrap_or("");
    dirs.iter().any(|d| {
        matches!(
            *d,
            "test" | "tests" | "spec" | "specs" | "__tests__" | "e2e" | "integration" | "fixtures" | "fixture" | "testdata" | "test-data" | "examples" | "example" | "samples" | "docs" | "doc" | "benchmarks" | "bench" | "hydo" | ".github" | "stubs" | "mocks" | "__mocks__" | "playground" | "demo" | "seeds" | "seeders" | "factories"
                // the scripts that bring an old install up to date: a fresh install's
                // statements already hold the current tables
                | "upgrade" | "upgrades"
        )
    }) || name.contains(".test.")
        || name.contains(".spec.")
        || name.ends_with("_test.go")
        || name.ends_with("_test.py")
        || name.starts_with("test_")
        || name.ends_with("test.php")
        || name.ends_with("_spec.rb")
}

/// `$db_prefix = 'app_';`, `"table_prefix": "app_"`: the literal assigned to a name that holds
/// `prefix`.
fn prefix_literal(l: &str) -> Option<String> {
    let i = l.find("prefix")?;
    let rest = &l[i + 6..];
    let op = rest.find(['=', ':'])?;
    let lhs = &rest[..op];
    if lhs
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || "_'\" ]>".contains(c)))
    {
        return None;
    }
    let after = rest[op..].trim_start_matches(['=', '>', ':', ' ']);
    let q = after.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let v: String = after[1..].chars().take_while(|c| *c != q).collect();
    let ok = v.len() >= 3
        && v.len() <= 12
        && v.ends_with('_')
        && v.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && v.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    ok.then_some(v)
}

/// A file of another dialect's schema than the database's (`Schema/Mssql.php` beside
/// `Schema/Postgres.php`).
fn other_dialect(rel: &str, dialect: &str) -> bool {
    let names: &[(&str, &[&str])] = &[
        ("postgres", &["postgres", "postgresql", "pgsql"]),
        ("mysql", &["mysql", "mariadb"]),
        ("sqlite", &["sqlite", "sqlite3"]),
        ("mssql", &["mssql", "sqlserver", "sqlsrv"]),
        ("oracle", &["oracle", "oci8"]),
    ];
    let words: Vec<&str> = rel.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    names
        .iter()
        .any(|(d, ws)| *d != dialect && words.iter().any(|w| ws.contains(w)))
}

/// A file of schema versions as functions (`function version_119`, ..., `function version_1`):
/// the versions in ascending order, so that a later rename comes after the table's creation.
fn versions_in_order(text: &str) -> String {
    let mut starts: Vec<(usize, u64)> = Vec::new();
    for kw in [
        "function version_",
        "def version_",
        "func version_",
        "fn version_",
    ] {
        let mut from = 0;
        while let Some(i) = text[from..].find(kw).map(|x| x + from) {
            let n: String = text[i + kw.len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(v) = n.parse() {
                starts.push((i, v));
            }
            from = i + kw.len();
        }
    }
    starts.sort();
    if starts.len() < 3 || starts.windows(2).all(|w| w[0].1 < w[1].1) {
        return text.to_string();
    }
    let mut parts: Vec<(u64, &str)> = Vec::new();
    for (k, (i, v)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map(|x| x.0).unwrap_or(text.len());
        parts.push((*v, &text[*i..end]));
    }
    parts.sort_by_key(|p| p.0);
    let mut out = text[..starts[0].0].to_string();
    for (_, p) in parts {
        out.push_str(p);
    }
    out
}

/// A sort key that orders numbers by value (`Version-1.0.9` before `Version-1.0.10`).
fn natural(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut txt = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !txt.is_empty() {
                out.push((0, 0, std::mem::take(&mut txt)));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((1, num.parse().unwrap_or(u64::MAX), std::mem::take(&mut num)));
            }
            txt.push(c);
        }
    }
    if !num.is_empty() {
        out.push((1, num.parse().unwrap_or(u64::MAX), num));
    }
    if !txt.is_empty() {
        out.push((0, 0, txt));
    }
    out
}

/// What the scan of a repository read.
#[derive(Default)]
pub struct Scan {
    pub schema: Schema,
    pub env: Env,
    /// Files whose declarations were read, by front end.
    pub by: std::collections::BTreeMap<&'static str, usize>,
    /// The table prefix that the repository's code uses by default (`'app_'`).
    pub prefix_default: Option<String>,
    /// Files of code and settings that name SQLite (a driver, a `file:` URL, a `.sqlite` path).
    pub lite_hint: usize,
}

fn django_label(root: &Path, rel: &str) -> String {
    let p = Path::new(rel);
    let mut dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
    if dir.file_name().is_some_and(|n| n == "models") {
        dir = dir.parent().map(Path::to_path_buf).unwrap_or_default();
    }
    if let Ok(t) = std::fs::read_to_string(root.join(&dir).join("apps.py")) {
        for l in t.lines() {
            let s = l.trim();
            if let Some(v) = s.strip_prefix("label") {
                if let Some(x) = orm::first_str(v) {
                    return x;
                }
            }
        }
    }
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "app".into())
}

/// Read the repository at `root`.
pub fn scan(root: &Path, dialect: Option<&str>) -> Scan {
    let mut files = Vec::new();
    crate::rules::walk(root, &mut files);
    let mut rels: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|f| {
            let rel = f
                .strip_prefix(root)
                .unwrap_or(&f)
                .to_string_lossy()
                .replace('\\', "/");
            (rel, f)
        })
        .collect();
    rels.sort_by_key(|(r, _)| natural(r));
    // a SQL file that a migration loads (`file_get_contents(__DIR__.'/schema.sql')`) is read where
    // that migration runs, not in the order of its name
    let mut moved: Vec<(usize, usize)> = Vec::new();
    for (si, (sr, _)) in rels.iter().enumerate() {
        let sl = sr.to_lowercase();
        if !sl.ends_with(".sql") {
            continue;
        }
        let (dir, base) = sl.rsplit_once('/').unwrap_or(("", sl.as_str()));
        for (ci, (cr, cf)) in rels.iter().enumerate() {
            let cl = cr.to_lowercase();
            if ci >= si
                || cl.rsplit_once('/').map(|x| x.0).unwrap_or("") != dir
                || !CODE.contains(&cl.rsplit_once('.').map(|x| x.1).unwrap_or(""))
            {
                continue;
            }
            let loads = std::fs::metadata(cf).is_ok_and(|m| m.len() < 200_000)
                && std::fs::read_to_string(cf).is_ok_and(|t| {
                    let tl = t.to_lowercase();
                    tl.contains(&format!("/{base}'"))
                        || tl.contains(&format!("/{base}\""))
                        || tl.contains(&format!("'{base}'"))
                        || tl.contains(&format!("\"{base}\""))
                });
            if loads {
                moved.push((si, ci));
                break;
            }
        }
    }
    if !moved.is_empty() {
        let mut order: Vec<usize> = Vec::with_capacity(rels.len());
        for i in 0..rels.len() {
            if moved.iter().any(|(si, _)| *si == i) {
                continue;
            }
            order.extend(moved.iter().filter(|(_, ci)| *ci == i).map(|(si, _)| *si));
            order.push(i);
        }
        let mut old: Vec<Option<(String, PathBuf)>> = rels.into_iter().map(Some).collect();
        rels = order.into_iter().filter_map(|i| old[i].take()).collect();
    }
    let mut sc = Scan::default();
    let mut settings_files: Vec<(String, String)> = Vec::new();
    let mut prefixes: std::collections::BTreeMap<String, usize> = Default::default();
    for (rel, f) in rels {
        let lower = rel.to_lowercase();
        let name = lower.rsplit('/').next().unwrap_or("").to_string();
        let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("").to_string();
        let sql_like =
            ext == "sql" || name.ends_with(".sql.postgres") || name.ends_with(".sql.mysql");
        if ext == "prisma" && !not_app(&rel) {
            if let Ok(text) = std::fs::read_to_string(&f) {
                if fronts::prisma(&mut sc.schema, &text, &rel) > 0 {
                    *sc.by.entry("prisma").or_default() += 1;
                }
            }
            continue;
        }
        let code = CODE.contains(&ext.as_str());
        let setting = SETTINGS.contains(&ext.as_str());
        if !(sql_like || code || setting) || not_app(&rel) {
            continue;
        }
        if dialect.is_some_and(|d| other_dialect(&lower, d)) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&f) else {
            continue;
        };
        if meta.len() > 3_000_000 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&f) else {
            continue;
        };
        if bytes.iter().take(4096).any(|b| *b == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let tl = text.to_lowercase();
        let migration = lower.split('/').any(|d| {
            d.contains("migrat") || d == "schema" || d == "install" || d == "upgrade" || d == "sql"
        });
        if sql_like {
            if schema::scan_text(&mut sc.schema, &text, &rel, true) > 0 {
                *sc.by.entry("sql").or_default() += 1;
            }
            continue;
        }
        if code {
            let mut read = false;
            if ext == "php"
                && (text.contains("Schema::create(") || text.contains("Schema::table("))
                && text.contains("Blueprint")
            {
                read |= orm::laravel(&mut sc.schema, &text, &rel) > 0;
                if read {
                    *sc.by.entry("laravel").or_default() += 1;
                }
            }
            if ext == "py"
                && !migration
                && (text.contains("from django.db import models") || text.contains("models.Model"))
                && text.contains("models.")
            {
                let label = django_label(root, &rel);
                if orm::django(&mut sc.schema, &text, &rel, &label) > 0 {
                    *sc.by.entry("django").or_default() += 1;
                    read = true;
                }
            }
            if ext == "py"
                && !migration
                && text.contains("__tablename__")
                && orm::sqlalchemy(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("sqlalchemy").or_default() += 1;
                read = true;
            }
            // Milestone 562 (tentative number): more front ends
            if ext == "php"
                && text.contains("dbforge->")
                && fronts::codeigniter(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("codeigniter").or_default() += 1;
            }
            if ext == "php"
                && !migration
                && text.contains("ORM\\Entity")
                && fronts::doctrine(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("doctrine").or_default() += 1;
                read = true;
            }
            if ext == "rb" && lower.contains("app/models/") && text.contains("enum") {
                fronts::rails_enums(&mut sc.schema, &text);
            }
            if ext == "rb"
                && (lower.ends_with("db/schema.rb") || lower.contains("db/migrate/"))
                && fronts::rails(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("rails").or_default() += 1;
                read = true;
            }
            let js = matches!(ext.as_str(), "js" | "mjs" | "cjs" | "ts");
            if js
                && migration
                && (text.contains("createTable(")
                    || text.contains("alterTable(")
                    || text.contains("addColumn("))
                && fronts::js_migrations(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("js migrations").or_default() += 1;
            }
            if js
                && text.contains("@Entity(")
                && fronts::typeorm_entities(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("typeorm").or_default() += 1;
            }
            if js
                && (text.contains("pgTable(")
                    || text.contains("mysqlTable(")
                    || text.contains("sqliteTable("))
                && fronts::drizzle(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("drizzle").or_default() += 1;
            }
            if ext == "go"
                && (text.contains("gorm:\"")
                    || text.contains("xorm:\"")
                    || text.contains("gorm.Model"))
                && fronts::go_structs(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("go structs").or_default() += 1;
            }
            if ext == "exs"
                && migration
                && text.contains("table(")
                && fronts::ecto(&mut sc.schema, &text, &rel) > 0
            {
                *sc.by.entry("ecto").or_default() += 1;
                read = true;
            }
            if !read
                && (tl.contains("create table")
                    || tl.contains("alter table")
                    || tl.contains("create unique index"))
            {
                let up = versions_in_order(&orm::up_part(&text));
                if schema::scan_text(&mut sc.schema, &up, &rel, false) > 0 {
                    *sc.by.entry("sql in code").or_default() += 1;
                }
            }
            if !migration {
                for (i, l) in text.lines().enumerate() {
                    if l.len() < 300 && (l.contains('<') || l.contains('>')) {
                        sc.env.code.push((rel.clone(), i + 1, l.to_lowercase()));
                    }
                    // a table prefix's default: a short literal assigned to a name with `prefix`
                    let ll = l.to_lowercase();
                    if l.len() < 300 && ll.contains("prefix") {
                        if let Some(v) = prefix_literal(&ll) {
                            let w = if ll.contains("db")
                                || ll.contains("database")
                                || ll.contains("table")
                            {
                                3
                            } else {
                                1
                            };
                            *prefixes.entry(v).or_default() += w;
                        }
                    }
                }
            }
        }
        if (code || setting) && tl.contains("sqlite") {
            sc.lite_hint += 1;
        }
        if (code && !migration || setting) && (tl.contains("limit") || tl.contains("max")) {
            settings_files.push((rel.clone(), text));
        }
    }
    sc.schema.settle();
    sc.env.settings = mine::open_settings(&settings_files);
    sc.prefix_default = prefixes.into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p);
    sc
}

// ---------------------------------------------------------------- where the checks connect

/// Where the checks of a folder connect, from its hydo.yaml and `helper_sql.conf`.
#[derive(Clone, Debug, Default)]
pub struct Target {
    pub dialect: Option<&'static str>,
    /// An endpoint of `helper_sql.conf` (`store=` of a SQL check).
    pub store: Option<String>,
    /// `helper_sql.conf`'s text to write, when the folder has none yet.
    pub conf: Option<String>,
    /// The shell prefix of a query through the database's own client in an app's service, for
    /// a database that runs inside it (no service of its own).
    pub in_service: Option<String>,
    /// The guest's folders of the services' files: (service, guest path, the service's path).
    pub dirs: Vec<(String, String, String)>,
    pub env: Vec<(String, String)>,
    /// How it was found, for the person.
    pub said: Vec<String>,
    /// An app's service whose folders on the data disk may hold a SQLite file, for an app that
    /// uses SQLite: (service, its folders as (guest path, the service's path)).
    pub lite: Option<(String, Vec<(String, String)>)>,
    /// Shell text that a check needs before its query command (the function that reads a
    /// SQLite file through the service's own reader).
    pub prelude: Option<String>,
}

const INFRA: &[&str] = &[
    "redis",
    "valkey",
    "keydb",
    "dragonfly",
    "memcached",
    "rabbitmq",
    "kafka",
    "redpanda",
    "nats",
    "elasticsearch",
    "opensearch",
    "meilisearch",
    "typesense",
    "clickhouse",
    "mongo",
    "etcd",
    "zookeeper",
    "consul",
    "nginx",
    "caddy",
    "traefik",
    "haproxy",
    "envoy",
    "mailpit",
    "mailhog",
    "minio",
    "prometheus",
    "grafana",
];

impl Target {
    /// A check can reach the database from the guest.
    pub fn reaches(&self) -> bool {
        self.store.is_some() || self.in_service.is_some()
    }
}

fn image_dialect(image: &str) -> Option<&'static str> {
    let i = image.to_lowercase();
    if i.contains("exporter") {
        return None;
    }
    let last = i
        .split('@')
        .next()
        .unwrap_or(&i)
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string();
    let name = last.split(':').next().unwrap_or("");
    if ["postgres", "pgvector", "postgis", "timescaledb"]
        .iter()
        .any(|k| name.contains(k))
    {
        Some("postgres")
    } else if ["mysql", "mariadb", "percona"]
        .iter()
        .any(|k| name.contains(k))
    {
        Some("mysql")
    } else {
        None
    }
}

/// The target of the checks of a folder whose hydo.yaml is `manifest` (its text) and whose
/// `helper_sql.conf` is `conf` (its text, when there is one).
pub fn target(manifest: &str, conf: Option<&str>) -> Target {
    let mut t = Target::default();
    let svcs = crate::autogen::services(manifest).unwrap_or_default();
    for s in &svcs {
        t.env.extend(s.env.iter().cloned());
    }
    if let Some(c) = conf {
        t.store = crate::rules::primary_of_conf(c);
        t.dialect = c.lines().find_map(|l| l.strip_prefix("dialect ")).map(|d| {
            if d.trim() == "mysql" {
                "mysql"
            } else {
                "postgres"
            }
        });
        if let Some(st) = &t.store {
            t.said.push(format!(
                "the checks query the endpoint {st} of workload/helper_sql.conf"
            ));
        }
    } else if let Some(db) = svcs
        .iter()
        .find(|s| image_dialect(&s.image).is_some() && !s.job)
    {
        if let Some((dialect, mut dsn, _)) = crate::autogen::sql_of(db) {
            // the database service names no database, and the app names the one it uses
            // (Mastodon's `DB_NAME: mastodon_production` beside PostgreSQL's default)
            let own = db.env.iter().any(|(k, v)| {
                matches!(
                    k.as_str(),
                    "POSTGRES_DB" | "MYSQL_DATABASE" | "MARIADB_DATABASE"
                ) && !v.is_empty()
            });
            let app_db = svcs.iter().filter(|s| s.name != db.name).find_map(|s| {
                s.env
                    .iter()
                    .find(|(k, v)| {
                        matches!(
                            k.as_str(),
                            "DB_NAME"
                                | "DB_DATABASE"
                                | "DATABASE_NAME"
                                | "POSTGRES_DB"
                                | "MYSQL_DATABASE"
                        ) && !v.is_empty()
                            && v.chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    })
                    .map(|(_, v)| v.clone())
            });
            if let (false, Some(name)) = (own, app_db) {
                let q = dsn.find('?').unwrap_or(dsn.len());
                if let Some(sl) = dsn[..q].rfind('/') {
                    if dsn[..sl].contains("@") {
                        dsn = format!("{}/{name}{}", &dsn[..sl], &dsn[q..]);
                        t.said.push(format!(
                            "the database {name} that an app's service names, on the service {}",
                            db.name
                        ));
                    }
                }
            }
            let argv: Vec<String> = [
                "--dialect",
                dialect,
                "--endpoint",
                &format!("{}={dsn}", db.name),
                "--workloads",
                "none",
            ]
            .iter()
            .map(|x| x.to_string())
            .collect();
            if let Ok((spec, _, _)) = crate::sqlgen::parse(&argv) {
                t.conf = Some(spec.conf());
                t.store = Some(db.name.clone());
                t.dialect = Some(if dialect == "mysql" {
                    "mysql"
                } else {
                    "postgres"
                });
                t.said.push(format!(
                    "the checks query the service {} ({dialect}) through hydo-sql",
                    db.name
                ));
            }
        }
    } else {
        // a database inside an app's own service: its client in that service's image
        for s in &svcs {
            let env = |k: &[&str]| {
                k.iter().find_map(|n| {
                    s.env
                        .iter()
                        .find(|(a, v)| a == n && !v.is_empty())
                        .map(|(_, v)| v.clone())
                })
            };
            if let (Some(pw), Some(db)) = (
                env(&["MYSQL_ROOT_PASSWORD", "MARIADB_ROOT_PASSWORD"]),
                env(&["MYSQL_DATABASE", "MARIADB_DATABASE", "DB_NAME"]),
            ) {
                t.in_service = Some(format!(
                    "hydo-oci {} mysql -uroot {} {} -N -B -e",
                    s.name,
                    sq(&format!("-p{pw}")),
                    sq(&db)
                ));
                t.dialect = Some("mysql");
                t.said.push(format!("the database runs inside the service {}: the checks use its own mysql client (hydo-oci)", s.name));
                break;
            }
            if let (Some(user), Some(db)) = (env(&["POSTGRES_USER"]), env(&["POSTGRES_DB"])) {
                t.in_service = Some(format!(
                    "hydo-oci {} psql -U {} -d {} -At -c",
                    s.name,
                    sq(&user),
                    sq(&db)
                ));
                t.dialect = Some("postgres");
                t.said.push(format!("the database runs inside the service {}: the checks use its own psql client (hydo-oci)", s.name));
                break;
            }
        }
    }
    // the services' folders on the data disk (`src: /data/vol/...`)
    if let Ok(v) = hydo_manifest::yaml::parse_yaml(manifest, "hydo.yaml") {
        for s in v
            .get("services")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let name = s
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let image = s
                .get("image_ref")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let last = image
                .split('@')
                .next()
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .split(':')
                .next()
                .unwrap_or("")
                .to_string();
            // a database's, a cache's or a broker's folder holds no file that an app's row names
            if image_dialect(&image).is_some() || INFRA.iter().any(|i| last.contains(i)) {
                continue;
            }
            let mut mine: Vec<(String, String)> = Vec::new();
            for m in s
                .get("mounts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                let (Some(src), Some(dst)) = (
                    m.get("src").and_then(Value::as_str),
                    m.get("dst").and_then(Value::as_str),
                ) else {
                    continue;
                };
                if src.starts_with("/data/") {
                    t.dirs
                        .push((name.clone(), src.to_string(), dst.to_string()));
                    mine.push((src.to_string(), dst.to_string()));
                }
            }
            if t.lite.is_none() && !mine.is_empty() {
                t.lite = Some((name.clone(), mine));
            }
        }
    }
    t
}

/// The shell function `hydo_lite '<query>' [rw]` of a check of a SQLite database: it finds the
/// SQLite files in the service's folders on the data disk, and runs the query in the service
/// (`hydo-oci`) with the first reader that its image has (sqlite3, python3, node). It prints
/// the rows with tabs between the values. A file without the query's table is passed over for
/// the next one. `rw` opens the file for writing (a planted change of `hydo rules check`).
pub fn lite_prelude(service: &str, dirs: &[(String, String)]) -> String {
    let reader = r#"f=$1; q=$2; m=${3:-ro}; ro=-readonly; [ "$m" = rw ] && ro=
if command -v sqlite3 >/dev/null 2>&1; then exec sqlite3 $ro -batch -noheader -separator "$(printf '\t')" "$f" "$q"; fi
if command -v python3 >/dev/null 2>&1; then exec python3 -c 'import sqlite3,sys
c=sqlite3.connect("file:"+sys.argv[1]+"?mode="+sys.argv[3],uri=True)
for r in c.execute(sys.argv[2]): print("\t".join("" if v is None else str(v) for v in r))
c.commit()' "$f" "$q" "$m"; fi
js='const {DatabaseSync}=require("node:sqlite");const d=new DatabaseSync(process.argv[1],{readOnly:process.argv[3]!=="rw"});const s=d.prepare(process.argv[2]);if(/^\s*(select|with)\b/i.test(process.argv[2])){for(const r of s.all())console.log(Object.values(r).map(v=>v===null?"":String(v)).join("\t"))}else{s.run()}'
if command -v node >/dev/null 2>&1; then o=$(node -e "$js" "$f" "$q" "$m" 2>&1); r=$?; case "$o" in *ERR_UNKNOWN_BUILTIN_MODULE*) exec node --experimental-sqlite -e "$js" "$f" "$q" "$m";; esac; [ -n "$o" ] && printf '%s\n' "$o"; exit $r; fi
echo "no SQLite reader (sqlite3, python3, node) in the service" >&2; exit 3"#;
    let finds: Vec<String> = dirs.iter().map(|(g, _)| sq(g)).collect();
    let mut map = String::new();
    for (g, d) in dirs {
        map.push_str(&format!(
            "    {g}*) p={d}${{f#{g}}};;\n",
            g = sq(g),
            d = sq(d)
        ));
    }
    format!(
        "HYDO_LITE={reader}
hydo_lite() {{
  last=''; n=0
  for f in $(find {finds} -type f 2>/dev/null | sort); do
    [ \"$(head -c 15 \"$f\" 2>/dev/null)\" = 'SQLite format 3' ] || continue
    n=$((n + 1))
    case \"$f\" in
{map}    *) continue;;
    esac
    o=$(hydo-oci {svc} sh -c \"$HYDO_LITE\" hydo-lite \"$p\" \"$1\" \"${{2:-ro}}\" 2>&1); rc=$?
    case \"$o\" in *'no such table'*|*'no such column'*) last=$o; continue;; esac
    if [ \"$rc\" = 0 ]; then [ -n \"$o\" ] && printf '%s\\n' \"$o\"; return 0; fi
    printf '%s\\n' \"$o\" >&2; return \"$rc\"
  done
  if [ -n \"$last\" ]; then printf '%s\\n' \"$last\" >&2; return 1; fi
  echo \"no SQLite file in {finds} ($n found)\" >&2; return 1
}}",
        reader = sq(reader),
        finds = finds.join(" "),
        svc = sq(service),
    )
}

// ---------------------------------------------------------------- one run of the miner

/// The promises of a repository for a folder's target.
pub struct Mined {
    pub scan_by: Vec<(String, usize)>,
    pub tables: usize,
    pub dialect: &'static str,
    pub prefix: Option<String>,
    pub promises: Vec<Promise>,
    pub target: Target,
}

pub fn propose(
    root: &Path,
    manifest: Option<&str>,
    conf: Option<&str>,
    prefix: Option<&str>,
) -> Mined {
    let mut target = manifest.map(|m| target(m, conf)).unwrap_or_default();
    let mut sc = scan(root, target.dialect);
    // no database service that the guest reaches, and an app that names SQLite: its database is
    // a file in the app's folders on the data disk, read through the service's own reader
    if !target.reaches() && sc.lite_hint >= 2 && !sc.schema.tables.is_empty() {
        if let Some((svc, dirs)) = target.lite.clone() {
            target.dialect = Some("sqlite");
            target.in_service = Some("hydo_lite".into());
            target.prelude = Some(lite_prelude(&svc, &dirs));
            target.said.push(format!(
                "no database service: the app names SQLite, so the checks read the SQLite file in the folders of the service {svc} ({}) with a reader of its image (sqlite3, python3 or node, through hydo-oci)",
                dirs.iter().map(|d| d.1.as_str()).collect::<Vec<_>>().join(", ")
            ));
            sc = scan(root, target.dialect);
        }
    }
    let dialect = target
        .dialect
        .unwrap_or(if sc.schema.votes.1 > sc.schema.votes.0 {
            "mysql"
        } else {
            "postgres"
        });
    let any_prefixed = sc.schema.tables.iter().any(|t| t.prefixed);
    let prefix = prefix.map(str::to_string).or_else(|| {
        if !any_prefixed {
            return None;
        }
        target
            .env
            .iter()
            .find(|(k, v)| {
                k.to_uppercase().contains("PREFIX")
                    && !v.is_empty()
                    && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .map(|(_, v)| v.clone())
            .or_else(|| sc.prefix_default.clone())
    });
    sc.env.dirs = target.dirs.clone();
    sc.env.in_service = target.in_service.clone();
    sc.env.store = target.store.clone();
    let sql = Sql {
        pg: dialect == "postgres",
        lite: dialect == "sqlite",
        prefix: prefix.clone(),
    };
    let mut promises = mine::mine(&sc.schema, &sql, &sc.env);
    // a database inside a service: each SQL check runs through its client
    if let Some(cmd) = &target.in_service {
        for p in &mut promises {
            if let Body::Sql {
                query,
                cases,
                mutate,
            } = &p.body
            {
                p.body = Body::Command {
                    run: in_service_check(cmd, query),
                    cases: Some(format!("{cmd} {}", sq(cases))),
                    // a planted change writes: the SQLite reader opens the file for writing
                    mutate: mutate.as_ref().map(|m| {
                        format!(
                            "{cmd} {}{}",
                            sq(m),
                            if target.prelude.is_some() { " rw" } else { "" }
                        )
                    }),
                };
            }
        }
    }
    // the shell text that the query command needs, before each command
    if let Some(pre) = &target.prelude {
        for p in &mut promises {
            if let Body::Command { run, cases, mutate } = &mut p.body {
                *run = format!("{pre}\n{run}");
                for x in [cases, mutate].into_iter().flatten() {
                    *x = format!("{pre}\n{x}");
                }
            }
        }
    }
    Mined {
        scan_by: sc.by.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        tables: sc.schema.tables.len(),
        dialect,
        prefix,
        promises,
        target,
    }
}

/// A SQL check through a client in a service: the rows it prints break the promise.
pub fn in_service_check(cmd: &str, query: &str) -> String {
    format!(
        "out=$({cmd} {} 2>/tmp/hydo-promise.err) || {{ cat /tmp/hydo-promise.err; echo \"cannot run the query\"; exit 2; }}\nif [ -z \"$out\" ]; then echo \"no rows\"; exit 0; fi\nprintf '%s\\n' \"$out\" | head -n 5\necho \"$(printf '%s\\n' \"$out\" | wc -l) rows where none may be\"\nexit 1",
        sq(query)
    )
}

/// The promise as a candidate of `hydo rules check`.
pub fn candidate(p: &Promise, store: Option<&str>) -> Candidate {
    let mut evidence = p.evidence.clone();
    for n in &p.notes {
        evidence.push(format!("note: {n}"));
    }
    let (kind, query, run, cases, mutate) = match &p.body {
        Body::Sql {
            query,
            cases,
            mutate,
        } => (
            "sql",
            Some(query.clone()),
            None,
            Some(cases.clone()),
            mutate.clone(),
        ),
        Body::Command { run, cases, mutate } => (
            "command",
            None,
            Some(run.clone()),
            cases.clone(),
            mutate.clone(),
        ),
    };
    Candidate {
        id: p.id.clone(),
        says: p.says.clone(),
        kind: kind.into(),
        confidence: p.confidence.into(),
        evidence,
        store: if kind == "sql" {
            store.map(str::to_string)
        } else {
            None
        },
        query,
        run,
        cases,
        mutate,
        within: Some(WITHIN),
    }
}

/// The promise's check file for hydo/checks/: (name, text, executable).
pub fn check_file(p: &Promise, store: Option<&str>) -> Option<(String, String, bool)> {
    let body = match &p.body {
        Body::Sql { query, .. } => format!(
            "hydo-sql none {} {}",
            sq(store.unwrap_or("\"$(sed -n 's/^endpoint \\([^ ]*\\).*/\\1/p' /hydo/workload/helper_sql.conf | head -n 1)\"")),
            sq(query)
        ),
        Body::Command { run, .. } => run.clone(),
    };
    let mut c = candidate(p, store);
    c.kind = "command".into();
    c.run = Some(fit_guard(&body, &p.id));
    crate::rules::check_file(
        &c,
        None,
        &format!(
            "proposed by promise mining (rule {}, confidence {}); drop it with `hydo rules propose --drop {}`",
            p.rule, p.confidence, p.id
        ),
    )
}

/// A promise's check, run as a shell function: when the database refuses its query because a
/// table or a column of the proposal is not there, the proposal does not fit this database. So
/// does a SQLite file that the service has no reader for, or no SQLite file at all. The
/// check then says so and holds, so that a wrong proposal is no failure of the app. Any other
/// answer stays: 0 holds, 1 broken, 2 cannot judge yet (a database that is still recovering).
pub fn fit_guard(body: &str, id: &str) -> String {
    format!(
        "promise() {{\n{body}\n}}\no=$(promise 2>&1); rc=$?\nprintf '%s\\n' \"$o\"\nif [ \"$rc\" != 0 ] && [ \"$rc\" != 1 ] && printf '%s\\n' \"$o\" | grep -qiE 'does not exist|doesn.t exist|unknown column|unknown table|no such table|no such column|no sqlite reader|no sqlite file'; then\n  echo \"this promise does not fit the database's tables, or the service has no reader of its SQLite file; drop it with: hydo rules propose --drop {id}\"\n  exit 0\nfi\nexit \"$rc\""
    )
}

// ---------------------------------------------------------------- the review file

/// A YAML string: double-quoted, escaped.
fn yq(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn block(key: &str, v: &str) -> String {
    let mut o = format!("    {key}: |\n");
    for l in v.lines() {
        if l.is_empty() {
            o.push('\n');
        } else {
            o.push_str(&format!("      {l}\n"));
        }
    }
    o
}

/// `hydo/promises.yaml`: every proposal as a candidate (format 1 of `hydo rules check`), and the
/// ids that a person dropped.
pub fn review_yaml(cands: &[Candidate], store: Option<&str>, dropped: &[String]) -> String {
    let mut o = String::from(
        "# The promises that `hydo rules propose` found in this repository (promise mining,\n\
         # `hydo guide rules`). Each is a candidate of `hydo rules check`: validate them on runs\n\
         # without faults with `hydo rules check hydo/promises.yaml --mutate`. `--write` wrote the\n\
         # checks of confidence medium and high into hydo/checks/ (eventually_promise_*).\n\
         # Drop a wrong one for good with `hydo rules propose --drop <id>`.\n\
         format: 1\n",
    );
    if let Some(s) = store {
        o.push_str(&format!("store: {s}\n"));
    }
    if !dropped.is_empty() {
        o.push_str("dropped:\n");
        for d in dropped {
            o.push_str(&format!("  - {d}\n"));
        }
    }
    o.push_str("rules:\n");
    for c in cands {
        o.push_str(&format!(
            "  - id: {}\n    says: {}\n    kind: {}\n    confidence: {}\n",
            c.id,
            yq(&c.says),
            c.kind,
            c.confidence
        ));
        if !c.evidence.is_empty() {
            o.push_str("    evidence:\n");
            for e in &c.evidence {
                o.push_str(&format!("      - {}\n", yq(e)));
            }
        }
        if let Some(q) = &c.query {
            o.push_str(&block("query", q));
        }
        if let Some(r) = &c.run {
            o.push_str(&block("run", r));
        }
        if let Some(x) = &c.cases {
            o.push_str(&block("cases", x));
        }
        if let Some(m) = &c.mutate {
            o.push_str(&block("mutate", m));
        }
        if let Some(w) = c.within {
            o.push_str(&format!("    within: {w}\n"));
        }
    }
    o
}

/// The ids under `dropped:` of a review file.
pub fn dropped_of(text: &str) -> Vec<String> {
    let Ok(v) = hydo_manifest::yaml::parse_yaml(text, "promises.yaml") else {
        return Vec::new();
    };
    v.get("dropped")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The files that writing the promises puts under a hydo/ folder: (path, text, executable).
/// Only confidence medium and high, unless `all`; never a dropped id.
pub fn files(
    m: &Mined,
    dropped: &[String],
    all: bool,
    has_conf: bool,
) -> Vec<(String, String, bool)> {
    let kept: Vec<&Promise> = m
        .promises
        .iter()
        .filter(|p| !dropped.contains(&p.id))
        .collect();
    let store = m.target.store.as_deref();
    let cands: Vec<Candidate> = kept.iter().map(|p| candidate(p, store)).collect();
    let mut out = vec![(
        "promises.yaml".to_string(),
        review_yaml(&cands, store, dropped),
        false,
    )];
    if !m.target.reaches() {
        return out;
    }
    let mut wrote_sql = false;
    for p in kept.iter().filter(|p| all || p.confidence != "low") {
        if let Some((name, text, exec)) = check_file(p, store) {
            wrote_sql |= matches!(p.body, Body::Sql { .. }) || text.contains("hydo-sql");
            out.push((format!("checks/{name}"), text, exec));
        }
    }
    if wrote_sql && !has_conf {
        if let Some(c) = &m.target.conf {
            out.push(("workload/helper_sql.conf".into(), c.clone(), false));
        }
    }
    out
}

// ---------------------------------------------------------------- `hydo rules propose`

pub const HELP: &str =
    "usage: hydo rules propose [DIR] [--hydo DIR] [--manifest FILE] [--table-prefix P]
                          [--write] [--all] [--drop ID[,ID...]] [--json] [--schema]
  Promise mining: the checks of what the app in DIR (default .) promises, proposed from its own
  declarations. It reads the tables, columns, keys and constraints of the repository's SQL files,
  of the SQL inside its migrations (any language), of Laravel, CodeIgniter, Rails, Knex, Kysely,
  Sequelize, TypeORM and Ecto migrations, of Django, SQLAlchemy, TypeORM and Doctrine models,
  Prisma schemas, Drizzle tables and Go structs with GORM or xorm tags, and the code that compares
  a column. Each rule knows no domain:
    not_negative      a quantity in stock (stock, qty, quantity, available, remaining) that the
                      database lets go below zero
    child_limit       a parent's limit (max_<rows>, <rows>_limit, capacity) bounds how many rows
                      refer to it (registrations of a form, submissions of a form)
    row_limit         a counter of a row never passes the maximum beside it (views, max_views)
    no_overlap        one bookable resource (a room, a seat, a provider) never has two bookings
                      whose times overlap
    single_choice     where a parent's flag `multiple` is off, an owner has one row, though the
                      unique key allows one per choice (a vote of a single-choice poll)
    open_limit        an owner never has more open rows (a start, no end) than a setting allows
    file_size         every file that a row names is there with the size that the row says
    idempotency_lock  no idempotency record stays locked after its request
    group_limit       a group's capacity (a quota's size) bounds the order rows of the things
                      that a table of pairs lists for it (the order positions of its items)
    pool_limit        at no time does a group of resources (the rooms of a room type) hold more
                      bookings than it has resources
    array_count       counts kept in an array (a poll's votes) never add up to more than the rows
                      they count, nor, where the flag `multiple` is off, to more than their owners
  A check counts only the live rows: those of the app's partial unique index when it has one,
  else not the soft-deleted, cancelled, rejected, draft or back-ordered rows. A promise that the
  database enforces itself (CHECK, UNSIGNED, a unique key) is not proposed.
  Each has a confidence: high (a setting states it), medium (the code compares the column, or the
  shape says it), low (only the names suggest it).
  Where the checks connect comes from hydo.yaml (--manifest, default <hydo>/hydo.yaml): the
  endpoint of workload/helper_sql.conf, else the database service (hydo-sql), else a database
  inside an app's service (its own client through hydo-oci), else, for an app that names SQLite,
  its SQLite file in a service's folders (the service's sqlite3, python3 or node, through
  hydo-oci). Each proposal has a planted change for `hydo rules check --mutate`. The table prefix that the code adds
  (`_DB_PREFIX_`) is --table-prefix, else a service's *PREFIX* variable, else the code's default.
  --write writes <hydo>/promises.yaml (every proposal, a candidates file of `hydo rules check`)
  and the checks of confidence medium and high (--all: also low) as
  <hydo>/checks/eventually_promise_*, with workload/helper_sql.conf when the folder has none.
  Each check may take 120 s after the faults to come true. --drop ID drops a proposal for good:
  it is listed under `dropped:` and its check is deleted. <hydo> is --hydo, default DIR/hydo.
  Validate the proposals on runs without faults: hydo rules check <hydo>/promises.yaml --mutate.
  --schema prints the tables, columns, keys and references that the scan read, and proposes
  nothing.";

pub fn cmd_propose(argv: &[String]) -> i32 {
    use crate::ctx::{die, take};
    let mut a = argv.to_vec();
    if a.iter().any(|x| x == "-h" || x == "--help") {
        println!("{HELP}");
        return 0;
    }
    let flag = |a: &mut Vec<String>, f: &str| match a.iter().position(|x| x == f) {
        Some(i) => {
            a.remove(i);
            true
        }
        None => false,
    };
    let json_out = flag(&mut a, "--json");
    let show_schema = flag(&mut a, "--schema");
    let write = flag(&mut a, "--write");
    let all = flag(&mut a, "--all");
    let drop = take(&mut a, "--drop");
    let manifest = take(&mut a, "--manifest");
    let prefix = take(&mut a, "--table-prefix");
    let hydo_dir = take(&mut a, "--hydo");
    if a.len() > 1 || a.first().is_some_and(|x| x.starts_with('-')) {
        die(&format!(
            "rules propose: unknown arguments {}\n{HELP}",
            a.join(" ")
        ));
    }
    let dir = PathBuf::from(a.first().cloned().unwrap_or_else(|| ".".into()));
    if !dir.is_dir() {
        die(&format!("{}: not a directory", dir.display()));
    }
    let hydo = hydo_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.join("hydo"));
    let review = hydo.join("promises.yaml");
    let mut dropped: Vec<String> = std::fs::read_to_string(&review)
        .map(|t| dropped_of(&t))
        .unwrap_or_default();
    if let Some(ids) = &drop {
        let Ok(text) = std::fs::read_to_string(&review) else {
            die(&format!(
                "--drop: {} is not there; write the proposals first with --write",
                review.display()
            ));
        };
        let (store, cands) =
            match crate::rules::parse_candidates(&text, &review.display().to_string()) {
                Ok(x) => x,
                Err(e) => die(&e),
            };
        for id in ids.split(',').map(str::trim).filter(|x| !x.is_empty()) {
            if !cands.iter().any(|c| c.id == id) && !dropped.iter().any(|d| d == id) {
                die(&format!(
                    "--drop {id}: no such proposal in {}",
                    review.display()
                ));
            }
            if !dropped.iter().any(|d| d == id) {
                dropped.push(id.to_string());
            }
            for n in [
                format!("eventually_{id}.sql"),
                format!("eventually_{id}"),
                format!("final_{id}.sql"),
                format!("final_{id}"),
            ] {
                let p = hydo.join("checks").join(&n);
                if p.is_file() && std::fs::remove_file(&p).is_ok() {
                    println!("hydo rules propose: deleted {}", p.display());
                }
            }
        }
        let kept: Vec<Candidate> = cands
            .into_iter()
            .filter(|c| !dropped.contains(&c.id))
            .collect();
        if let Err(e) = std::fs::write(&review, review_yaml(&kept, store.as_deref(), &dropped)) {
            die(&format!("{}: {e}", review.display()));
        }
        println!("hydo rules propose: dropped {ids}; {} lists it under dropped:, so it is not proposed again", review.display());
        return 0;
    }
    let mpath = manifest
        .map(PathBuf::from)
        .unwrap_or_else(|| hydo.join("hydo.yaml"));
    let mtext = std::fs::read_to_string(&mpath).ok();
    let conf_path = hydo.join("workload/helper_sql.conf");
    let conf = std::fs::read_to_string(&conf_path).ok();
    if show_schema {
        // the schema model that the scan read: what the rules see
        let target = mtext
            .as_deref()
            .map(|m| target(m, conf.as_deref()))
            .unwrap_or_default();
        let sc = scan(&dir, target.dialect);
        for t in &sc.schema.tables {
            println!(
                "{} ({}, {}){}",
                t.key(),
                t.source,
                t.at.show(),
                if t.pk.is_empty() {
                    String::new()
                } else {
                    format!(" key ({})", t.pk.join(", "))
                }
            );
            for c in &t.cols {
                println!(
                    "  {} {}{}{}{}",
                    c.name,
                    c.ty,
                    if c.array { "[]" } else { "" },
                    if c.nullable { "" } else { " not null" },
                    if c.dead.is_empty() {
                        String::new()
                    } else {
                        format!(" (not counted: {})", c.dead.join(", "))
                    }
                );
            }
            for u in &t.uniques {
                println!(
                    "  unique ({}){}",
                    u.cols.join(", "),
                    u.pred
                        .as_ref()
                        .map(|p| format!(" where {p}"))
                        .unwrap_or_default()
                );
            }
            for f in &t.fks {
                println!("  ({}) refers to {}", f.cols.join(", "), f.table);
            }
        }
        return 0;
    }
    let m = propose(&dir, mtext.as_deref(), conf.as_deref(), prefix.as_deref());
    if json_out {
        let v: Vec<Value> = m
            .promises
            .iter()
            .map(|p| {
                let c = candidate(p, m.target.store.as_deref());
                json!({
                    "id": p.id, "rule": p.rule, "says": p.says, "confidence": p.confidence,
                    "evidence": p.evidence, "notes": p.notes, "kind": c.kind, "query": c.query,
                    "run": c.run, "cases": c.cases, "mutate": c.mutate, "within": c.within,
                    "store": c.store, "dropped": dropped.contains(&p.id),
                })
            })
            .collect();
        let out = json!({
            "dir": dir.display().to_string(), "tables": m.tables, "dialect": m.dialect,
            "prefix": m.prefix, "read": m.scan_by.iter().map(|(k, v)| json!({"from": k, "files": v})).collect::<Vec<_>>(),
            "target": m.target.said, "promises": v,
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        print!("{}", text_report(&dir, &m, &dropped, mtext.is_some()));
    }
    if write {
        let fs = files(&m, &dropped, all, conf.is_some());
        for (rel, text, exec) in &fs {
            let p = hydo.join(rel);
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Err(e) = std::fs::write(&p, text) {
                die(&format!("{}: {e}", p.display()));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(
                    &p,
                    std::fs::Permissions::from_mode(if *exec { 0o755 } else { 0o644 }),
                );
            }
        }
        if !json_out {
            println!(
                "hydo rules propose: wrote {} files under {}",
                fs.len(),
                hydo.display()
            );
        }
    }
    0
}

pub fn text_report(dir: &Path, m: &Mined, dropped: &[String], has_manifest: bool) -> String {
    let mut o = String::new();
    let read: Vec<String> = m.scan_by.iter().map(|(k, v)| format!("{v} {k}")).collect();
    o.push_str(&format!(
        "hydo rules propose {}: {} tables ({}), {}{}\n",
        dir.display(),
        m.tables,
        if read.is_empty() {
            "no schema found".to_string()
        } else {
            format!("from {}", read.join(", "))
        },
        m.dialect,
        m.prefix
            .as_ref()
            .map(|p| format!(", table prefix {p}"))
            .unwrap_or_default()
    ));
    for s in &m.target.said {
        o.push_str(&format!("  {s}\n"));
    }
    if !has_manifest {
        o.push_str("  no hydo.yaml: the checks name no endpoint, and the file rule (the services' folders) is not tried\n");
    } else if !m.target.reaches() {
        o.push_str("  no database that the guest reaches (no SQL service in hydo.yaml, no workload/helper_sql.conf, no database client inside a service): --write writes only hydo/promises.yaml\n");
    }
    let shown: Vec<&Promise> = m
        .promises
        .iter()
        .filter(|p| !dropped.contains(&p.id))
        .collect();
    o.push_str(&format!(
        "{} promises proposed{}:\n",
        shown.len(),
        if dropped.is_empty() {
            String::new()
        } else {
            format!(" ({} dropped before)", dropped.len())
        }
    ));
    for (i, p) in shown.iter().enumerate() {
        o.push_str(&format!(
            "\n{}. [{}] {}\n   {}\n",
            i + 1,
            p.confidence,
            p.id,
            p.says
        ));
        for e in &p.evidence {
            o.push_str(&format!("   evidence: {e}\n"));
        }
        for n in &p.notes {
            o.push_str(&format!("   counts: {n}\n"));
        }
        match &p.body {
            Body::Sql { query, .. } => o.push_str(&format!("   check: {query}\n")),
            Body::Command { run, .. } => o.push_str(&format!(
                "   check: a shell check ({} lines)\n",
                run.lines().count()
            )),
        }
    }
    if shown.is_empty() {
        o.push_str("  none\n");
    }
    o
}

// ---------------------------------------------------------------- hydo onboard --auto

/// The promise files of `hydo onboard --auto` for the generated folder: the folder's files so
/// far (`have`, to see its `helper_sql.conf`) and the manifest. Returns the files and a line
/// for the person.
pub fn for_auto(
    top: &Path,
    manifest: &str,
    have: &[(String, String)],
) -> (Vec<(String, String, bool)>, Option<String>) {
    let conf = have
        .iter()
        .find(|(p, _)| p == "workload/helper_sql.conf")
        .map(|(_, t)| t.as_str());
    let m = propose(top, Some(manifest), conf, None);
    if m.promises.is_empty() {
        return (Vec::new(), None);
    }
    let fs = files(&m, &[], false, conf.is_some());
    let checks: Vec<&str> = fs
        .iter()
        .filter(|(p, _, _)| p.starts_with("checks/"))
        .map(|(p, _, _)| p.as_str())
        .collect();
    let said = format!(
        "promise mining: {} promises from the repository's schema and code (hydo/promises.yaml); {} written as checks ({}){}",
        m.promises.len(),
        checks.len(),
        if checks.is_empty() { "none of confidence medium or high".to_string() } else { checks.iter().map(|c| c.trim_start_matches("checks/")).collect::<Vec<_>>().join(", ") },
        if m.promises.len() > checks.len() { "; the others are in hydo/promises.yaml for `hydo rules check`" } else { "" }
    );
    (fs, Some(said))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The checks run in a shell: a fake hydo-sql stands for the database.
    #[cfg(unix)]
    #[test]
    fn the_shell_checks_judge_files_and_proposals_that_do_not_fit() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("hydo-promise-sh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::create_dir_all(d.join("files/x")).unwrap();
        std::fs::write(d.join("files/x/a.png"), b"12345").unwrap();
        std::fs::write(d.join("files/b.png"), b"").unwrap();
        let fake = d.join("bin/hydo-sql");
        let run = |script: &str, rows: &str, rc: i32| -> (i32, String) {
            std::fs::write(&fake, format!("#!/bin/sh\nprintf '%s' '{rows}'\n[ {rc} = 0 ] || echo 'ERROR: relation \"files\" does not exist' >&2\nexit {rc}\n")).unwrap();
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
            let o = std::process::Command::new("sh")
                .arg("-c")
                .arg(script)
                .env("PATH", format!("{}:/usr/bin:/bin", d.join("bin").display()))
                .output()
                .unwrap();
            (
                o.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&o.stdout).into_owned(),
            )
        };
        let dirs = vec![d.join("files").display().to_string()];
        let body = mine::file_check_script(
            "hydo-sql read sql db 'q'",
            "sed -n 's/^{\"r\":\"\\(.*\\)\"}$/\\1/p'",
            &dirs,
        );
        let check = fit_guard(&body, "promise_f");
        let (rc, out) = run(&check, "{\"r\":\"5 a.png\"}\n{\"r\":\"3 b.png\"}\n", 0);
        assert_eq!(rc, 1, "{out}");
        assert!(out.contains("2 rows, 2 files found, 1 with another size, 0 without a file; b.png: 0 bytes, its row says 3"), "{out}");
        let (rc, out) = run(&check, "{\"r\":\"5 x/a.png\"}\n", 0);
        assert_eq!(rc, 0, "{out}");
        let (rc, out) = run(&check, "", 2);
        assert_eq!(rc, 0, "{out}");
        assert!(
            out.contains(
                "no reader of its SQLite file; drop it with: hydo rules propose --drop promise_f"
            ),
            "{out}"
        );
        let sqlcheck = fit_guard("hydo-sql none db 'SELECT 1'", "promise_s");
        let (rc, _) = run(&sqlcheck, "db: 1 rows where none may be", 1);
        assert_eq!(rc, 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A check of a SQLite file: `hydo_lite` finds the file, and the reader of the service (here
    /// python3, through a fake hydo-oci that runs the command here) answers the query.
    #[cfg(unix)]
    #[test]
    fn a_sqlite_file_read_through_the_service() {
        use std::os::unix::fs::PermissionsExt;
        let ok = std::process::Command::new("python3")
            .args(["-c", "import sqlite3"])
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("no python3 with sqlite3: skipped");
            return;
        }
        let d = std::env::temp_dir().join(format!("hydo-promise-lite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::create_dir_all(d.join("data/db")).unwrap();
        let db = d.join("data/db/app.sqlite");
        let made = std::process::Command::new("python3")
            .arg("-c")
            .arg("import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('create table seats (id integer primary key, seats_left int)'); c.execute('insert into seats values (1, -2), (2, 3)'); c.commit()")
            .arg(&db)
            .status()
            .unwrap();
        assert!(made.success());
        let fake = d.join("bin/hydo-oci");
        std::fs::write(&fake, "#!/bin/sh\nshift\nexec \"$@\"\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data = d.join("data").display().to_string();
        let pre = lite_prelude("app", &[(data.clone(), data.clone())]);
        let run = |q: &str| {
            let script = format!(
                "{pre}\n{}",
                fit_guard(&in_service_check("hydo_lite", q), "promise_x")
            );
            let o = std::process::Command::new("sh")
                .arg("-c")
                .arg(&script)
                .env(
                    "PATH",
                    format!(
                        "{}:{}",
                        d.join("bin").display(),
                        std::env::var("PATH").unwrap_or_default()
                    ),
                )
                .output()
                .unwrap();
            (
                o.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&o.stdout).into_owned(),
            )
        };
        let (rc, out) = run("SELECT id, seats_left FROM seats WHERE seats_left < 0");
        assert_eq!(rc, 1, "{out}");
        assert!(
            out.contains("1\t-2") && out.contains("1 rows where none may be"),
            "{out}"
        );
        let (rc, out) = run("SELECT id FROM seats WHERE seats_left > 100");
        assert_eq!(rc, 0, "{out}");
        let (rc, out) = run("SELECT id FROM missing_table");
        assert_eq!(rc, 0, "{out}");
        assert!(out.contains("does not fit"), "{out}");
        // a planted change opens the file for writing
        let w = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!(
                "{pre}\nhydo_lite 'UPDATE seats SET seats_left = -1 WHERE id = 2' rw"
            ))
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    d.join("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .status()
            .unwrap();
        assert!(w.success());
        let (rc, out) = run("SELECT id FROM seats WHERE seats_left < 0");
        assert!(rc == 1 && out.contains("2 rows where none may be"), "{out}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn versions_and_dialects() {
        let t = "<?php\nfunction version_3(PDO $pdo) { $pdo->exec('ALTER TABLE a RENAME TO b'); }\nfunction version_2(PDO $pdo) {}\nfunction version_1(PDO $pdo) { $pdo->exec('CREATE TABLE a (id int)'); }\n";
        let o = versions_in_order(t);
        assert!(
            o.find("version_1").unwrap() < o.find("version_3").unwrap(),
            "{o}"
        );
        let mut s = Schema::default();
        schema::scan_text(&mut s, &o, "Schema/Postgres.php", false);
        assert!(s.table("b").is_some() && s.table("a").is_none());
        assert!(other_dialect("app/schema/mssql.php", "postgres"));
        assert!(!other_dialect("app/schema/postgres.php", "postgres"));
        assert!(!other_dialect("db/migrations/001_init.sql", "postgres"));
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["Version-1.0.10.ts", "Version-1.0.2.js", "Version-1.0.9.ts"];
        v.sort_by_key(|s| natural(s));
        assert_eq!(
            v,
            vec!["Version-1.0.2.js", "Version-1.0.9.ts", "Version-1.0.10.ts"]
        );
    }

    #[test]
    fn review_file_round_trips_through_the_candidates_parser() {
        let p = Promise {
            id: "promise_x".into(),
            rule: "not_negative",
            says: "The \"qty\" never goes below zero.".into(),
            confidence: "medium",
            evidence: vec!["a.sql:3: the column".into()],
            body: Body::Sql {
                query: "SELECT \"id\" FROM \"t\" WHERE \"qty\" < 0".into(),
                cases: "SELECT count(*) FROM \"t\"".into(),
                mutate: Some("UPDATE \"t\" SET \"qty\" = -1".into()),
            },
            notes: vec!["only where manage_stock is on".into()],
        };
        let c = candidate(&p, Some("db"));
        let y = review_yaml(
            std::slice::from_ref(&c),
            Some("db"),
            &["promise_old".into()],
        );
        let (store, cs) = crate::rules::parse_candidates(&y, "promises.yaml").expect("parses");
        assert_eq!(store.as_deref(), Some("db"));
        assert_eq!(cs[0].query, c.query);
        assert_eq!(cs[0].says, c.says);
        assert_eq!(cs[0].within, Some(WITHIN));
        assert_eq!(dropped_of(&y), vec!["promise_old".to_string()]);
        let (name, text, exec) = check_file(&p, Some("db")).unwrap();
        assert_eq!(name, "eventually_promise_x");
        assert!(exec);
        assert!(
            text.starts_with("#!/bin/sh\n# hydo: within=120 after=commands\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "promise() {\nhydo-sql none 'db' 'SELECT \"id\" FROM \"t\" WHERE \"qty\" < 0'\n}\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn targets_from_the_manifest() {
        let m = "format: 1\nname: x\nservices:\n  - name: app\n    image_ref: \"acme/app:1\"\n    addr: 10.89.0.11\n    port: 3000\n    mounts:\n      - {src: /data/vol/bind-uploads, dst: /app/uploads}\n  - name: database\n    image_ref: \"postgres:16\"\n    env:\n      POSTGRES_PASSWORD: \"pw\"\n      POSTGRES_USER: \"u\"\n      POSTGRES_DB: \"d\"\n    port: 5432\n    addr: 10.89.0.12\n    mounts:\n      - {src: /data/vol/pg, dst: /var/lib/postgresql/data}\n";
        let t = target(m, None);
        assert_eq!(t.store.as_deref(), Some("database"));
        assert_eq!(t.dialect, Some("postgres"));
        assert!(t.conf.as_deref().unwrap().contains(
            "endpoint database postgres://u:pw@10.89.0.12:5432/d?sslmode=disable primary"
        ));
        assert_eq!(
            t.dirs,
            vec![(
                "app".to_string(),
                "/data/vol/bind-uploads".to_string(),
                "/app/uploads".to_string()
            )]
        );
        let named = "format: 1\nname: x\nservices:\n  - name: web\n    image_ref: \"acme/social:1\"\n    env:\n      DB_NAME: \"social_production\"\n  - name: db\n    image_ref: \"postgres:14-alpine\"\n    env:\n      POSTGRES_PASSWORD: \"pw\"\n    port: 5432\n    addr: 10.89.0.12\n";
        let t = target(named, None);
        assert!(
            t.conf
                .as_deref()
                .unwrap()
                .contains("@10.89.0.12:5432/social_production?sslmode=disable"),
            "{:?}",
            t.conf
        );
        let one = "format: 1\nname: x\nservices:\n  - name: qlo\n    image_ref: \"acme/hotel:1\"\n    env:\n      MYSQL_ROOT_PASSWORD: \"rootpw\"\n      MYSQL_DATABASE: \"hotel\"\n";
        let t = target(one, None);
        assert_eq!(
            t.in_service.as_deref(),
            Some("hydo-oci qlo mysql -uroot '-prootpw' 'hotel' -N -B -e")
        );
        assert_eq!(t.dialect, Some("mysql"));
    }

    #[test]
    fn a_repository_end_to_end() {
        let d = std::env::temp_dir().join(format!("hydo-promises-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src/migrations")).unwrap();
        std::fs::create_dir_all(d.join("src/shop")).unwrap();
        std::fs::create_dir_all(d.join("tests")).unwrap();
        std::fs::write(
            d.join("src/migrations/Version-1.0.2.js"),
            "export default async (c) => {\n  await execute(c, `CREATE TABLE product_inventory (\n    \"id\" INT PRIMARY KEY,\n    \"qty\" INT NOT NULL DEFAULT 0\n  )`);\n};\n",
        )
        .unwrap();
        std::fs::write(
            d.join("src/shop/cart.js"),
            "if (item.qty > inventory.qty) {\n  throw new Error('not enough');\n}\n",
        )
        .unwrap();
        // a schema file that the first migration loads is read before the later migrations
        std::fs::write(
            d.join("src/migrations/schema.sql"),
            "CREATE TABLE tickets (id int primary key, title text);",
        )
        .unwrap();
        std::fs::write(
            d.join("src/migrations/2020_01_01_init.php"),
            "<?php\nDB::unprepared(file_get_contents(__DIR__.'/schema.sql'));\n",
        )
        .unwrap();
        std::fs::write(
            d.join("src/migrations/2024_09_20_rename.php"),
            "<?php\nuse Illuminate\\Database\\Schema\\Blueprint;\nSchema::rename('tickets', 'products');\nSchema::table('products', function (Blueprint $table) { $table->string('note'); });\n",
        )
        .unwrap();
        std::fs::write(
            d.join("tests/fixture.sql"),
            "CREATE TABLE seats (id int primary key, seats_left int);",
        )
        .unwrap();
        let sc = scan(&d, None);
        assert!(
            sc.schema.table("tickets").is_none(),
            "{:?}",
            sc.schema.tables
        );
        assert_eq!(
            sc.schema.table("products").unwrap().pk,
            vec!["id".to_string()]
        );
        let m = propose(&d, None, None, None);
        assert_eq!(m.tables, 2);
        assert_eq!(m.promises.len(), 1);
        assert_eq!(m.promises[0].confidence, "medium");
        assert!(
            m.promises[0]
                .evidence
                .iter()
                .any(|e| e.starts_with("src/shop/cart.js:1")),
            "{:?}",
            m.promises[0].evidence
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
