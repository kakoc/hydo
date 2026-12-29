//! The rules of promise mining (docs/design/promise-mining.md): from the schema model and the
//! repository's code, the promises that the app keeps in its code and not in its database, each
//! as a check that runs after the faults heal. The rules know no domain: they read the shapes of
//! the tables (a quantity column, a limit beside a list, a range of time per resource, a
//! single-choice flag, a lock of an idempotency record) and the names that say what a column
//! means.

use super::schema::{Col, Schema, Table};

/// camelCase or PascalCase to snake_case (`maxViews` -> `max_views`, `noteId` -> `note_id`).
pub fn snake(s: &str) -> String {
    let mut out = String::new();
    let cs: Vec<char> = s.chars().collect();
    for (i, c) in cs.iter().enumerate() {
        if c.is_uppercase() {
            let prev_lower = i > 0 && (cs[i - 1].is_lowercase() || cs[i - 1].is_ascii_digit());
            let next_lower = cs.get(i + 1).is_some_and(|n| n.is_lowercase());
            if i > 0
                && (prev_lower || (next_lower && cs[i - 1].is_uppercase()))
                && !out.ends_with('_')
            {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else if *c == '-' || *c == ' ' {
            out.push('_');
        } else {
            out.push(*c);
        }
    }
    out
}

pub fn words(s: &str) -> Vec<String> {
    snake(s)
        .split('_')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn singular(w: &str) -> String {
    if let Some(b) = w.strip_suffix("ies") {
        format!("{b}y")
    } else if w.ends_with("sses")
        || w.ends_with("xes")
        || w.ends_with("ches")
        || w.ends_with("shes")
    {
        w[..w.len() - 2].to_string()
    } else if w.ends_with('s') && !w.ends_with("ss") && w.len() > 3 {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

fn is_int(c: &Col) -> bool {
    let t = c.ty.as_str();
    [
        "int",
        "serial",
        "decimal",
        "numeric",
        "number",
        "double",
        "float",
        "real",
        "money",
        "smallint",
        "bigint",
        "tinyint",
        "mediumint",
    ]
    .iter()
    .any(|k| t.contains(k))
        && !t.contains("interval")
        && !t.contains("point")
}

fn is_bool(c: &Col) -> bool {
    c.ty.contains("bool") || c.ty == "tinyint" || c.ty == "bit"
}

fn is_time(c: &Col) -> bool {
    let t = c.ty.as_str();
    t.contains("time")
        || t.contains("date")
        || t == "timestamptz"
        || t.contains("int") && c.name.to_lowercase().ends_with("_at")
}

fn is_text(c: &Col) -> bool {
    let t = c.ty.as_str();
    t.contains("char")
        || t.contains("text")
        || t == "string"
        || t == "uuid"
        || t.contains("varying")
        || t == "enum"
        || t.is_empty()
}

// ---------------------------------------------------------------- the dialect

/// How a check's SQL names things in one dialect.
#[derive(Clone, Debug)]
pub struct Sql {
    pub pg: bool,
    /// SQLite (`pg` is false): MySQL's quoting, which SQLite reads too, with SQLite's casts and
    /// `||`.
    pub lite: bool,
    /// The table prefix that the code adds (`app_`), when the schema's names have one.
    pub prefix: Option<String>,
}

impl Sql {
    pub fn id(&self, name: &str, quoted: bool) -> String {
        if self.pg {
            if quoted {
                format!("\"{}\"", name.replace('"', "\"\""))
            } else {
                format!("\"{}\"", name.to_lowercase())
            }
        } else {
            format!("`{}`", name.replace('`', "``"))
        }
    }
    pub fn col(&self, c: &Col) -> String {
        self.id(&c.name, c.quoted)
    }
    pub fn table(&self, t: &Table) -> String {
        let name = match (&self.prefix, t.prefixed) {
            (Some(p), true) => format!("{p}{}", t.name),
            _ => t.name.clone(),
        };
        let quoted = t.quoted || (t.prefixed && self.pg);
        match &t.schema {
            // a dialect's default schema (`public`, SQL Server's `dbo` in a schema file of
            // another dialect) is no schema of the app's database
            Some(s) if !matches!(s.to_lowercase().as_str(), "public" | "dbo") => {
                format!("{}.{}", self.id(s, false), self.id(&name, quoted))
            }
            Some(_) => self.id(&name, quoted),
            None => self.id(&name, quoted),
        }
    }
    /// `c` is true (a boolean, or a number other than 0).
    pub fn truth(&self, a: &str, c: &Col) -> String {
        if self.pg && c.ty.contains("bool") {
            format!("{a}{} IS TRUE", self.col(c))
        } else {
            format!("{a}{} <> 0", self.col(c))
        }
    }
    pub fn falsity(&self, a: &str, c: &Col) -> String {
        if self.pg && c.ty.contains("bool") {
            format!("{a}{} IS NOT TRUE", self.col(c))
        } else {
            format!("COALESCE({a}{}, 0) = 0", self.col(c))
        }
    }
    fn text(&self, e: &str) -> String {
        if self.pg || self.lite {
            format!("CAST({e} AS TEXT)")
        } else {
            format!("CAST({e} AS CHAR)")
        }
    }
    /// The type of a cast to an integer.
    fn int(&self) -> &'static str {
        if self.pg || self.lite {
            "INTEGER"
        } else {
            "SIGNED"
        }
    }
    /// Text joined: `a || ' ' || b`, MySQL's `CONCAT(a, ' ', b)`.
    fn concat(&self, parts: &[String]) -> String {
        if self.pg || self.lite {
            parts.join(" || ")
        } else {
            format!("CONCAT({})", parts.join(", "))
        }
    }
    /// A condition that picks the first row of `t` (by its key `pk`) among those of `w`: a
    /// planted change of one row. The inner query is materialized (an aggregate), so MySQL lets
    /// an UPDATE of the same table use it.
    pub fn first_row(&self, tn: &str, pk: &str, w: &str) -> String {
        format!("{pk} IN (SELECT hydo_pk FROM (SELECT min({pk}) AS hydo_pk FROM {tn}{w}) hydo_x)")
    }
}

// ---------------------------------------------------------------- what a proposal is

/// The check of one promise.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// A query that returns the rows that break the promise, with a count of the rows it
    /// judges, and a change of the data that must break it.
    Sql {
        query: String,
        cases: String,
        mutate: Option<String>,
    },
    /// A shell check (exit 0 holds, 1 broken, 2 cannot judge), with a command whose last line
    /// counts the cases it judges, and a planted change of the state that must break it.
    Command {
        run: String,
        cases: Option<String>,
        mutate: Option<String>,
    },
}

/// One proposed promise.
#[derive(Clone, Debug, PartialEq)]
pub struct Promise {
    pub id: String,
    /// The rule that found it.
    pub rule: &'static str,
    pub says: String,
    /// `high`: stated by a constraint or a setting, `medium`: the code compares it, `low`: only
    /// the names suggest it.
    pub confidence: &'static str,
    pub evidence: Vec<String>,
    pub body: Body,
    /// What the check leaves out, and why (soft-deleted rows, a partial index's predicate).
    pub notes: Vec<String>,
}

/// What the rules know besides the schema.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// The app's code lines (path, line number, lower-case text), without tests and migrations.
    pub code: Vec<(String, usize, String)>,
    /// Settings that limit open rows: (the key, its default, where).
    pub settings: Vec<(String, Option<i64>, String)>,
    /// The guest's folders of the app's files: (service, guest path, the path in the service).
    pub dirs: Vec<(String, String, String)>,
    /// How a check reaches the database from the guest: None, or the shell prefix of a command
    /// that runs one query (`hydo-oci app mysql ... -e`).
    pub in_service: Option<String>,
    /// The hydo-sql endpoint (for `hydo-sql read sql <endpoint>` in a shell check).
    pub store: Option<String>,
}

impl Env {
    /// Code lines that mention `col` (as written or in snake case) as a word and compare it.
    fn compared(&self, names: &[String], also: &[&str]) -> Option<String> {
        // a camelCase property of the same column reads as one lower-case word
        let mut names = names.to_vec();
        for n in names.clone() {
            let joined = n.replace('_', "");
            if joined.len() > 4 && !names.contains(&joined) {
                names.push(joined);
            }
        }
        for (f, n, l) in &self.code {
            // a page or a component that shows the value enforces nothing
            if is_view(f) {
                continue;
            }
            if !names.iter().any(|c| has_word(l, c)) || !has_comparison(l) {
                continue;
            }
            if !also.is_empty() && !also.iter().any(|w| l.contains(w)) {
                continue;
            }
            return Some(format!("{f}:{n}"));
        }
        None
    }
}

/// A file of the user interface: a template, a view or a component of the front end.
pub fn is_view(f: &str) -> bool {
    let l = f.to_lowercase();
    let name = l.rsplit('/').next().unwrap_or("");
    l.split('/').any(|d| {
        matches!(
            d,
            "template"
                | "templates"
                | "view"
                | "views"
                | "components"
                | "component"
                | "pages"
                | "frontend"
                | "client"
                | "ui"
                | "web"
                | "public"
                | "assets"
                | "static"
                | "resources"
        )
    }) || name.ends_with(".blade.php")
        || name.ends_with(".tsx")
        || name.ends_with(".jsx")
        || name.ends_with(".vue")
        || name.ends_with(".svelte")
}

pub fn has_word(l: &str, w: &str) -> bool {
    if w.is_empty() {
        return false;
    }
    l.match_indices(w).any(|(i, _)| {
        let before = l[..i].chars().next_back();
        let after = l[i + w.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// The line compares two values (`<`, `>`, `<=`, `>=`), not an arrow or a tag.
pub fn has_comparison(l: &str) -> bool {
    let mut s = l.to_string();
    for x in [
        "<=>", "->", "=>", "<<", ">>", "<?php", "?>", "</", "/>", "<!--", "-->", "<-",
    ] {
        s = s.replace(x, " ");
    }
    s.contains('<') || s.contains('>')
}

// ---------------------------------------------------------------- finding tables by name

/// The names that tables share at their start (`tt2_`, `wp_`), stripped for matching.
pub fn common_firsts(s: &Schema) -> Vec<String> {
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for t in &s.tables {
        let w = words(&t.name);
        if w.len() > 1 {
            *counts.entry(w[0].clone()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, n)| *n >= 3)
        .map(|(w, _)| w)
        .collect()
}

/// The words of a table's name without a shared first word.
fn bare_words(t: &Table, firsts: &[String]) -> Vec<String> {
    let w = words(&t.name);
    if w.len() > 1 && firsts.contains(&w[0]) {
        w[1..].to_vec()
    } else {
        w
    }
}

/// The answers of [`parent_of`] for one schema, by (schema, table, column): the index of the
/// table referred to and its column.
type ParentCache = std::collections::HashMap<(usize, String, String), Option<(usize, String)>>;

thread_local! {
    /// The rules ask the same question many times (a scan of 200 tables asked it millions of
    /// times). [`mine`] empties it.
    static PARENTS: std::cell::RefCell<ParentCache> = Default::default();
}

/// The table that a column refers to: its foreign key, else a name such as `form_id`,
/// `id_room`, `noteId` or `user`. Returns the table and the column it refers to.
pub fn parent_of<'a>(
    s: &'a Schema,
    t: &Table,
    col: &str,
    firsts: &[String],
) -> Option<(&'a Table, String)> {
    let key = (s as *const Schema as usize, t.key(), col.to_lowercase());
    if let Some(hit) = PARENTS.with(|m| m.borrow().get(&key).cloned()) {
        return hit.map(|(i, r)| (&s.tables[i], r));
    }
    let found = parent_uncached(s, t, col, firsts);
    let stored = found.as_ref().and_then(|(p, r)| {
        s.tables
            .iter()
            .position(|x| std::ptr::eq(x, *p))
            .map(|i| (i, r.clone()))
    });
    PARENTS.with(|m| m.borrow_mut().insert(key, stored));
    found
}

fn parent_uncached<'a>(
    s: &'a Schema,
    t: &Table,
    col: &str,
    firsts: &[String],
) -> Option<(&'a Table, String)> {
    if let Some(f) = t
        .fks
        .iter()
        .find(|f| f.cols.len() == 1 && f.cols[0].eq_ignore_ascii_case(col))
    {
        let p = s.table(&f.table).or_else(|| {
            let last = f.table.rsplit('.').next().unwrap_or(&f.table);
            s.tables.iter().find(|x| x.name.eq_ignore_ascii_case(last))
        });
        if let Some(p) = p {
            let r = f
                .refs
                .first()
                .cloned()
                .or_else(|| p.pk.first().cloned())
                .unwrap_or_else(|| "id".into());
            return Some((p, r));
        }
    }
    let w = words(col);
    let base: Vec<String> = if w.last().is_some_and(|x| x == "id") && w.len() > 1 {
        w[..w.len() - 1].to_vec()
    } else if w.first().is_some_and(|x| x == "id") && w.len() > 1 {
        w[1..].to_vec()
    } else {
        w.clone()
    };
    if base.is_empty() {
        return None;
    }
    let b = base.join("_");
    let cands: Vec<&Table> = s
        .tables
        .iter()
        .filter(|p| p.key() != t.key())
        .filter(|p| {
            let n = snake(&p.name);
            let bw = bare_words(p, firsts).join("_");
            [n.as_str(), bw.as_str()]
                .iter()
                .any(|x| *x == b || singular(x) == b || *x == super::orm::plural(&b))
        })
        .collect();
    let p = match cands.as_slice() {
        [one] => *one,
        many if !many.is_empty() => many
            .iter()
            .find(|p| snake(&p.name) == b || snake(&p.name) == super::orm::plural(&b))
            .copied()
            .unwrap_or(many[0]),
        _ => return None,
    };
    let r =
        p.pk.first()
            .cloned()
            .or_else(|| p.col("id").map(|c| c.name.clone()))?;
    Some((p, r))
}

/// The predicate of the rows that count, for a table: a partial unique index's `WHERE` (the
/// app's own word for its live rows), else no soft-deleted, cancelled or draft row.
pub fn live_rows(sql: &Sql, t: &Table, alias: &str) -> (Vec<String>, Vec<String>) {
    live_rows_by(sql, t, alias, None)
}

/// [`live_rows`], preferring the partial unique index that holds the column `by` (the one that
/// says which rows of one parent count), else the one with the longest predicate.
pub fn live_rows_by(
    sql: &Sql,
    t: &Table,
    alias: &str,
    by: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let mut conds = Vec::new();
    let mut notes = Vec::new();
    let partial: Vec<&super::schema::Uniq> = t
        .uniques
        .iter()
        .filter(|u| u.pred.as_deref().is_some_and(|p| p != "partial"))
        .collect();
    let pick = by
        .and_then(|b| {
            partial
                .iter()
                .filter(|u| u.cols.iter().any(|c| c.eq_ignore_ascii_case(b)))
                .max_by_key(|u| u.pred.as_ref().map(String::len))
        })
        .or_else(|| {
            partial
                .iter()
                .max_by_key(|u| u.pred.as_ref().map(String::len))
        });
    if let Some(u) = pick.filter(|_| alias.is_empty()) {
        let p = u.pred.clone().unwrap_or_default();
        conds.push(format!("({p})"));
        notes.push(format!(
            "only the rows of the app's partial unique index ({})",
            u.at.show()
        ));
        return (conds, notes);
    }
    for c in &t.cols {
        let n = snake(&c.name);
        let w = words(&c.name);
        let flag = |x: &[&str]| w.iter().any(|y| x.contains(&y.as_str()));
        if (n == "deleted_at"
            || n == "cancelled_at"
            || n == "canceled_at"
            || n == "voided_at"
            || n == "archived_at"
            || n == "refunded_at"
            || n == "rejected_at"
            || n == "withdrawn_at")
            && c.nullable
        {
            conds.push(format!("{alias}{} IS NULL", sql.col(c)));
            notes.push(format!("not the rows with {}", c.name));
        } else if is_bool(c)
            && (w.first().is_some_and(|x| x == "is") || w.len() == 1)
            && flag(&[
                "deleted",
                "cancelled",
                "canceled",
                "refunded",
                "voided",
                "archived",
                "rejected",
                "withdrawn",
                "expired",
            ])
        {
            conds.push(sql.falsity(alias, c));
            notes.push(format!("not the rows with {}", c.name));
        } else if is_int(c)
            && !c.dead.is_empty()
            && (n == "status" || n == "state" || n.ends_with("_status") || n.ends_with("_state"))
        {
            // a status kept as a number: the app's codes of its cancelled values
            conds.push(format!(
                "({alias}{c0} IS NULL OR {alias}{c0} NOT IN ({}))",
                c.dead.join(", "),
                c0 = sql.col(c)
            ));
            notes.push(format!(
                "not the rows whose {} has the app's code of a cancelled or expired value ({})",
                c.name,
                c.dead.join(", ")
            ));
        } else if is_bool(c) && n.contains("back_order") {
            conds.push(sql.falsity(alias, c));
            notes.push(format!("not the back orders ({})", c.name));
        } else if is_text(c)
            && (n == "status" || n == "state" || n.ends_with("_status") || n.ends_with("_state"))
            && !c.ty.contains("int")
            && !c.ty.is_empty()
            // the state of an address is no status
            && !(n == "state" && t.cols.iter().any(|x| matches!(snake(&x.name).as_str(), "city" | "country" | "zip" | "zipcode" | "postcode" | "postal_code" | "address")))
        {
            // the app's own codes of those values (`STATUS_CANCELED = "c"`)
            let codes = if c.dead.is_empty() {
                String::new()
            } else {
                format!(
                    " AND {alias}{} NOT IN ({})",
                    sql.col(c),
                    c.dead
                        .iter()
                        .map(|v| format!("'{}'", v.replace('\'', "''")))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            conds.push(format!(
                "({alias}{c0} IS NULL OR LOWER({t0}) NOT IN ('draft', 'partial', 'cancelled', 'canceled', 'rejected', 'withdrawn', 'refunded', 'deleted', 'expired', 'failed', 'void', 'voided', 'abandoned'){codes})",
                c0 = sql.col(c),
                t0 = sql.text(&format!("{alias}{}", sql.col(c)))
            ));
            notes.push(format!(
                "not the rows whose {} says draft, partial, cancelled, rejected, withdrawn, refunded, deleted, expired, failed, void or abandoned{}",
                c.name,
                if c.dead.is_empty() {
                    String::new()
                } else {
                    format!(" (the app's codes {})", c.dead.join(", "))
                }
            ));
        }
    }
    (conds, notes)
}

fn and(conds: &[String]) -> String {
    if conds.is_empty() {
        "TRUE".into()
    } else {
        conds.join(" AND ")
    }
}

fn where_(conds: &[String]) -> String {
    if conds.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conds.join(" AND "))
    }
}

fn id_of(rule: &str, t: &Table, col: &str) -> String {
    let raw = format!("promise_{rule}_{}_{}", snake(&t.name), snake(col));
    let mut s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    s.truncate(80);
    s
}

fn pk_of(t: &Table) -> Option<&Col> {
    t.pk.first().and_then(|p| t.col(p)).or_else(|| t.col("id"))
}

// ---------------------------------------------------------------- the rules

const STOCK_EXACT: &[&str] = &[
    "stock",
    "qty",
    "quantity",
    "inventory",
    "in_stock",
    "stock_qty",
    "stock_quantity",
    "available_quantity",
    "quantity_available",
    "qty_available",
    "available_qty",
    "units_available",
    "available_units",
    "quantity_left",
    "qty_left",
    "remaining_quantity",
    "quantity_remaining",
    "seats_left",
    "seats_available",
    "available_seats",
    "tickets_left",
    "tickets_available",
    "places_left",
    "available_places",
    "spots_left",
    "stock_level",
    "on_hand",
    "quantity_on_hand",
    "qty_on_hand",
];
/// Words of a quantity that only stock has (a `qty` of an order line is no stock).
const STOCK_WORDS: &[&str] = &[
    "stock",
    "inventory",
    "available",
    "remaining",
    "left",
    "on_hand",
];
/// Words of tables whose quantities may be negative: movements, logs, adjustments.
const LEDGER_WORDS: &[&str] = &[
    "log",
    "logs",
    "history",
    "histories",
    "movement",
    "movements",
    "transaction",
    "transactions",
    "journal",
    "journals",
    "ledger",
    "ledgers",
    "adjustment",
    "adjustments",
    "audit",
    "audits",
    "delta",
    "deltas",
    "change",
    "changes",
    "stat",
    "stats",
    "statistics",
    "report",
    "reports",
    "snapshot",
    "snapshots",
    "archive",
    "import",
    "imports",
    "export",
    "exports",
    "tmp",
    "temp",
    "event",
    "events",
    "entry",
    "entries",
];
const LINE_WORDS: &[&str] = &[
    "item", "items", "line", "lines", "cart", "carts", "basket", "baskets", "wishlist", "detail",
    "details", "request", "requests",
];
/// Words of tables that hold what is sold or booked, whose quantity a sale takes from.
const HOLDER_WORDS: &[&str] = &[
    "product",
    "products",
    "inventory",
    "inventories",
    "stock",
    "stocks",
    "variant",
    "variants",
    "sku",
    "skus",
    "article",
    "articles",
    "good",
    "goods",
    "ticket",
    "tickets",
    "room",
    "rooms",
    "seat",
    "seats",
    "slot",
    "slots",
    "offer",
    "offers",
    "listing",
    "listings",
    "warehouse",
    "warehouses",
    "catalog",
    "merchandise",
    "coupon",
    "coupons",
    "voucher",
    "vouchers",
    "quota",
    "quotas",
    "allocation",
    "allocations",
    "availability",
    "attribute",
    "attributes",
    "edition",
    "editions",
    "plan",
    "plans",
];
/// Words of a column that lets some rows sell past zero (back orders).
const OVERSELL_WORDS: &[&str] = &[
    "backorder",
    "backorders",
    "back_order",
    "out_of_stock",
    "oversell",
    "overselling",
    "allow_negative",
    "negative",
];
const MANAGE_FLAGS: &[&str] = &[
    "manage_stock",
    "track_stock",
    "track_inventory",
    "manage_inventory",
    "track_quantity",
    "inventory_tracking",
    "stock_management",
    "manage_quantity",
    "is_stock_managed",
    "track_qty",
];

/// R1: a quantity in stock is never below zero.
fn not_negative(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    for t in &s.tables {
        let tw = bare_words(t, firsts);
        if tw.iter().any(|w| LEDGER_WORDS.contains(&w.as_str())) {
            continue;
        }
        let line_table = tw.iter().any(|w| LINE_WORDS.contains(&w.as_str()));
        for c in &t.cols {
            let n = snake(&c.name);
            if !is_int(c) || !STOCK_EXACT.contains(&n.as_str()) {
                continue;
            }
            let stocky = STOCK_WORDS.iter().any(|w| n.contains(w));
            if line_table && !stocky {
                continue;
            }
            if !stocky && !tw.iter().any(|w| HOLDER_WORDS.contains(&w.as_str())) {
                continue;
            }
            // the database refuses a negative value itself
            if c.unsigned
                || c.check
                    .as_deref()
                    .is_some_and(|k| k.contains(">=") || k.contains('>'))
                || t.checks.iter().any(|k| {
                    has_word(&k.to_lowercase(), &c.name.to_lowercase())
                        && (k.contains(">=") || k.contains('>'))
                })
            {
                continue;
            }
            let Some(pk) = pk_of(t) else { continue };
            let mut conds = vec![format!("{} < 0", sql.col(c))];
            let mut notes = Vec::new();
            if let Some(f) = t
                .cols
                .iter()
                .find(|x| MANAGE_FLAGS.contains(&snake(&x.name).as_str()))
            {
                conds.push(sql.truth("", f));
                notes.push(format!("only where {} is on", f.name));
            }
            let (live, ln) = live_rows(sql, t, "");
            conds.extend(live.clone());
            notes.extend(ln);
            let names = vec![c.name.to_lowercase(), n.clone()];
            let mut code = env.compared(&names, &[]);
            let oversell = t.cols.iter().find(|x| {
                let sn = snake(&x.name);
                OVERSELL_WORDS.iter().any(|w| sn.contains(w))
            });
            if let Some(o) = oversell {
                notes.push(format!("the table has {}: the app may let some rows sell below zero (back orders), so this stays a low-confidence proposal", o.name));
                code = None;
            }
            let tn = sql.table(t);
            let judged: Vec<String> = conds[1..].to_vec();
            let mutate = format!(
                "UPDATE {tn} SET {c0} = -1 WHERE {f}",
                c0 = sql.col(c),
                f = sql.first_row(&tn, &sql.col(pk), &where_(&judged))
            );
            let mut evidence = vec![format!(
                "{}: the column {}.{} ({})",
                c.at.show(),
                t.name,
                c.name,
                c.ty
            )];
            if let Some(k) = &code {
                evidence.push(format!("{k}: the code compares {}", c.name));
            }
            out.push(Promise {
                id: id_of("not_negative", t, &c.name),
                rule: "not_negative",
                says: format!("The quantity {} of {} never goes below zero: the app sells or takes no more than it has.", c.name, t.name),
                confidence: if code.is_some() { "medium" } else { "low" },
                evidence,
                body: Body::Sql {
                    query: format!("SELECT {p}, {c0} FROM {tn} WHERE {w}", p = sql.col(pk), c0 = sql.col(c), w = and(&conds)),
                    cases: format!("SELECT count(*) FROM {tn}{}", where_(&judged)),
                    mutate: Some(mutate),
                },
                notes,
            });
        }
    }
}

const LIMIT_EXCLUDE: &[&str] = &[
    "length",
    "len",
    "size",
    "bytes",
    "byte",
    "chars",
    "characters",
    "width",
    "height",
    "age",
    "attempts",
    "attempt",
    "retries",
    "retry",
    "tries",
    "duration",
    "time",
    "seconds",
    "secs",
    "minutes",
    "mins",
    "hours",
    "days",
    "weeks",
    "months",
    "years",
    "hour",
    "day",
    "week",
    "month",
    "year",
    "delay",
    "timeout",
    "ttl",
    "interval",
    "rate",
    "price",
    "amount",
    "value",
    "score",
    "per",
    "page",
    "file",
    "files",
    "upload",
    "uploads",
    "depth",
    "level",
    "version",
    "zoom",
    "distance",
    "weight",
    "speed",
    "memory",
    "cpu",
    "disk",
    "concurrency",
    "parallel",
    "batch",
    "results",
    "rows",
    "lines",
    "words",
    "digits",
    "decimals",
    "precision",
    "scale",
    "radius",
    "temperature",
    "discount",
    "percent",
    "percentage",
    "budget",
    "cost",
    "fee",
    "total",
    "sum",
    "balance",
    "credit",
    "debit",
    "quantity",
    "qty",
    "number",
    "num",
    "lookahead",
    "stack",
];

/// The words of what a limit column limits: `max_submissions_count` -> `submissions`,
/// `registration_limit` -> `registration`; empty for `capacity`, `limit`, `max`.
fn limit_of(n: &str) -> Option<Vec<String>> {
    let w = words(n);
    let lim = ["max", "maximum", "limit", "capacity", "quota", "cap"];
    let has = w.iter().any(|x| lim.contains(&x.as_str()));
    if !has || w.iter().any(|x| LIMIT_EXCLUDE.contains(&x.as_str())) {
        return None;
    }
    let rest: Vec<String> = w
        .into_iter()
        .filter(|x| {
            !lim.contains(&x.as_str())
                && !matches!(x.as_str(), "count" | "allowed" | "hard" | "soft")
        })
        .collect();
    if rest.iter().any(|x| matches!(x.as_str(), "min" | "minimum")) {
        return None;
    }
    Some(rest)
}

/// R2: a parent's limit bounds how many rows refer to it.
fn child_limit(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    for p in &s.tables {
        for l in &p.cols {
            if !is_int(l) {
                continue;
            }
            let Some(what) = limit_of(&l.name) else {
                continue;
            };
            let Some(ppk) = pk_of(p) else { continue };
            // the tables that refer to p, with their column
            let mut kids: Vec<(&Table, String)> = Vec::new();
            for c in &s.tables {
                if c.key() == p.key() {
                    continue;
                }
                for col in &c.cols {
                    let cw = words(&col.name);
                    // who changed a row is no owner of it
                    if cw.last().is_some_and(|w| w == "by")
                        && !matches!(cw.first().map(String::as_str), Some("created" | "owned"))
                        || cw.first().is_some_and(|w| w == "last")
                    {
                        continue;
                    }
                    if let Some((pt, _)) = parent_of(s, c, &col.name, firsts) {
                        // a table of pairs links the parent to other things: its rows are no
                        // rows that the limit counts (rule group_limit counts through it)
                        if pt.key() == p.key()
                            && !kids.iter().any(|(k, _)| k.key() == c.key())
                            && pair_table(s, c, p, firsts).is_none()
                        {
                            kids.push((c, col.name.clone()));
                        }
                    }
                }
            }
            let stems: Vec<String> = what.iter().map(|w| singular(w)).collect();
            let named: Vec<&(&Table, String)> = kids
                .iter()
                .filter(|(k, _)| {
                    let kw: Vec<String> =
                        bare_words(k, firsts).iter().map(|w| singular(w)).collect();
                    !stems.is_empty() && stems.iter().all(|st| kw.contains(st))
                })
                .collect();
            // the table named exactly for what the limit counts wins (survey_submissions over
            // anonymous_submissions for submission_limit)
            let exact: Vec<&(&Table, String)> = named
                .iter()
                .copied()
                .filter(|(k, _)| {
                    bare_words(k, firsts)
                        .iter()
                        .map(|w| singular(w))
                        .collect::<Vec<_>>()
                        == stems
                })
                .collect();
            let chosen: Vec<&(&Table, String)> = if !exact.is_empty() {
                exact
            } else if !stems.is_empty() {
                named
            } else {
                // `capacity`, `limit`: only when one table refers to the parent
                let plain: Vec<&(&Table, String)> = kids
                    .iter()
                    .filter(|(k, _)| {
                        !bare_words(k, firsts).iter().any(|w| {
                            matches!(
                                w.as_str(),
                                "lang"
                                    | "langs"
                                    | "translation"
                                    | "translations"
                                    | "setting"
                                    | "settings"
                                    | "meta"
                                    | "tag"
                                    | "tags"
                                    | "image"
                                    | "images"
                                    | "log"
                                    | "logs"
                            )
                        })
                    })
                    .collect();
                if plain.len() == 1 {
                    plain
                } else {
                    Vec::new()
                }
            };
            for (c, fk) in chosen {
                let Some(fkc) = c.col(fk) else { continue };
                let (live, mut notes) = live_rows_by(sql, c, "", Some(fk));
                let pn = sql.table(p);
                let cn = sql.table(c);
                let sub = format!(
                    "SELECT {f} AS hydo_ref FROM {cn}{w}",
                    f = sql.col(fkc),
                    w = where_(&live)
                );
                let lim = format!("p.{}", sql.col(l));
                let query = format!(
                    "SELECT p.{pk} AS {pa}, {lim} AS hydo_limit, count(*) AS hydo_rows FROM {pn} p JOIN ({sub}) c ON c.hydo_ref = p.{pk} WHERE {lim} > 0 GROUP BY p.{pk}, {lim} HAVING count(*) > {lim}",
                    pk = sql.col(ppk),
                    pa = sql.id("parent", false),
                );
                let mutate = format!(
                    "UPDATE {pn} SET {l0} = 1 WHERE {pk} IN (SELECT hydo_ref FROM (SELECT {f} AS hydo_ref FROM {cn}{w} GROUP BY {f} HAVING count(*) >= 2) x)",
                    l0 = sql.col(l),
                    pk = sql.col(ppk),
                    f = sql.col(fkc),
                    w = where_(&live)
                );
                let names = vec![l.name.to_lowercase(), snake(&l.name)];
                let code = env.compared(
                    &names,
                    &["count", "len(", ".length", "size(", "total", "number"],
                );
                notes.insert(
                    0,
                    format!("only where {} is above 0 (0 or no value: no limit)", l.name),
                );
                let mut evidence = vec![
                    format!(
                        "{}: the column {}.{} ({})",
                        l.at.show(),
                        p.name,
                        l.name,
                        l.ty
                    ),
                    format!(
                        "{}: {}.{} refers to {}",
                        fkc.at.show(),
                        c.name,
                        fkc.name,
                        p.name
                    ),
                ];
                if let Some(k) = &code {
                    evidence.push(format!("{k}: the code compares {} with a count", l.name));
                }
                out.push(Promise {
                    id: id_of("child_limit", p, &format!("{}_{}", l.name, c.name)),
                    rule: "child_limit",
                    says: format!(
                        "A row of {} never has more rows of {} than its {} (when it is set above 0).",
                        p.name, c.name, l.name
                    ),
                    // `capacity` or `limit` alone does not say what it counts
                    confidence: if code.is_some() && !stems.is_empty() { "medium" } else { "low" },
                    evidence,
                    body: Body::Sql {
                        query,
                        cases: format!("SELECT count(*) FROM {pn} WHERE {} > 0", sql.col(l)),
                        mutate: Some(mutate),
                    },
                    notes,
                });
            }
        }
    }
}

const USED_WORDS: &[&str] = &[
    "used",
    "uses",
    "usage",
    "usages",
    "sold",
    "redeemed",
    "redemptions",
    "redemption",
    "consumed",
    "booked",
    "taken",
    "claimed",
    "issued",
    "registered",
    "applied",
    "count",
    "views",
    "downloads",
    "current",
];

/// R3: a counter of a row never passes the limit beside it (`views` and `max_views`,
/// `redeemed` and `max_usages`, `quantity_sold` and `quantity_available`).
fn row_limit(s: &Schema, sql: &Sql, env: &Env, out: &mut Vec<Promise>) {
    let usage = |w: &str| {
        matches!(
            w,
            "use"
                | "uses"
                | "usage"
                | "usages"
                | "redeemed"
                | "redemption"
                | "redemptions"
                | "used"
        )
    };
    for t in &s.tables {
        let Some(pk) = pk_of(t) else { continue };
        for l in &t.cols {
            if !is_int(l) {
                continue;
            }
            let Some(what) = limit_of(&l.name) else {
                continue;
            };
            if what.is_empty() {
                continue;
            }
            let stem: Vec<String> = what.iter().map(|w| singular(w)).collect();
            for u in &t.cols {
                if u.name == l.name || !is_int(u) {
                    continue;
                }
                let uw: Vec<String> = words(&u.name);
                if limit_of(&u.name).is_some() {
                    continue;
                }
                let us: Vec<String> = uw
                    .iter()
                    .filter(|w| !USED_WORDS.contains(&w.as_str()) || what.contains(w))
                    .map(|w| singular(w))
                    .collect();
                // the counter's name says that it counts (views, uses, sold), not a setting beside
                // the maximum (adults beside max_adults)
                let counts = uw.iter().any(|w| USED_WORDS.contains(&w.as_str()));
                let same_stem = counts
                    && !us.is_empty()
                    && us == stem
                    && (uw.len() > us.len()
                        || uw.iter().map(|w| singular(w)).collect::<Vec<_>>() == stem);
                let usage_pair = stem.iter().all(|w| usage(w)) && uw.iter().all(|w| usage(w));
                if !(same_stem || usage_pair) {
                    continue;
                }
                let tn = sql.table(t);
                let names = vec![l.name.to_lowercase(), snake(&l.name)];
                let code = env.compared(&names, &[]);
                let mut evidence = vec![format!(
                    "{}: the columns {}.{} and {}",
                    l.at.show(),
                    t.name,
                    u.name,
                    l.name
                )];
                if let Some(k) = &code {
                    evidence.push(format!("{k}: the code compares {}", l.name));
                }
                let (live, mut notes) = live_rows(sql, t, "");
                notes.insert(0, format!("only where {} is above 0", l.name));
                let mut judged = vec![format!("{} > 0", sql.col(l))];
                judged.extend(live);
                let mut bad = judged.clone();
                bad.push(format!("{} > {}", sql.col(u), sql.col(l)));
                let mutate = format!(
                    "UPDATE {tn} SET {u0} = {l0} + 1 WHERE {f}",
                    u0 = sql.col(u),
                    l0 = sql.col(l),
                    f = sql.first_row(&tn, &sql.col(pk), &where_(&judged))
                );
                out.push(Promise {
                    id: id_of("row_limit", t, &u.name),
                    rule: "row_limit",
                    says: format!(
                        "The {} of a row of {} never passes its {} (when it is set above 0).",
                        u.name, t.name, l.name
                    ),
                    confidence: if code.is_some() { "medium" } else { "low" },
                    evidence,
                    body: Body::Sql {
                        query: format!(
                            "SELECT {p}, {u0}, {l0} FROM {tn} WHERE {w}",
                            p = sql.col(pk),
                            u0 = sql.col(u),
                            l0 = sql.col(l),
                            w = and(&bad)
                        ),
                        cases: format!("SELECT count(*) FROM {tn} WHERE {}", and(&judged)),
                        mutate: Some(mutate),
                    },
                    notes,
                });
            }
        }
    }
}

const RANGES: &[(&str, &str)] = &[
    ("date_from", "date_to"),
    ("check_in", "check_out"),
    ("checkin", "checkout"),
    ("check_in_date", "check_out_date"),
    ("arrival", "departure"),
    ("arrival_date", "departure_date"),
    ("start_date", "end_date"),
    ("start_datetime", "end_datetime"),
    ("start_time", "end_time"),
    ("starts_at", "ends_at"),
    ("start_at", "end_at"),
    ("begins_at", "ends_at"),
    ("from_date", "to_date"),
    ("start", "end"),
    ("begin", "end"),
    ("from", "to"),
];
const BOOKABLE: &[&str] = &[
    "room",
    "rooms",
    "seat",
    "seats",
    "bed",
    "beds",
    "desk",
    "desks",
    "court",
    "courts",
    "vehicle",
    "vehicles",
    "car",
    "cars",
    "cabin",
    "berth",
    "locker",
    "spot",
    "parking",
    "resource",
    "resources",
    "equipment",
    "asset",
    "assets",
    "provider",
    "providers",
    "staff",
    "employee",
    "doctor",
    "instructor",
    "therapist",
    "venue",
    "boat",
    "bike",
    "machine",
    "studio",
    "space",
    "unit",
];
const PARTY: &[&str] = &[
    "order",
    "customer",
    "user",
    "guest",
    "client",
    "booker",
    "member",
    "patient",
    "attendee",
    "reservation",
    "booking",
    "account",
    "person",
    "contact",
    "owner",
    "cart",
];
const NOT_BOOKING: &[&str] = &[
    "cart",
    "carts",
    "basket",
    "draft",
    "drafts",
    "hold",
    "holds",
    "quote",
    "quotes",
    "wishlist",
    "price",
    "prices",
    "pricing",
    "rate",
    "rates",
    "rule",
    "rules",
    "restriction",
    "restrictions",
    "disable",
    "disabled",
    "blocked",
    "block",
    "availability",
    "plan",
    "plans",
    "feature",
    "features",
    "season",
    "seasons",
    "template",
    "templates",
    "log",
    "logs",
    "history",
    "lang",
    "translation",
    "status",
];

/// The shape of a booking table: a time range, a bookable resource, and a party.
struct Booking<'a> {
    from: &'a Col,
    to: &'a Col,
    res: &'a Col,
    party: &'a Col,
}

fn booking_shape(t: &Table) -> Option<Booking<'_>> {
    let tw = words(&t.name);
    if tw.iter().any(|w| NOT_BOOKING.contains(&w.as_str())) {
        return None;
    }
    let (from, to) = RANGES.iter().find_map(|(a, b)| {
        let f = t.cols.iter().find(|c| snake(&c.name) == *a && is_time(c))?;
        let e = t.cols.iter().find(|c| snake(&c.name) == *b && is_time(c))?;
        Some((f, e))
    })?;
    let res = t.cols.iter().find(|c| {
        let w = words(&c.name);
        // a one-word column names a resource (`room`), not a count of them (`seats`)
        (w.contains(&"id".to_string()) || w.len() == 1 && singular(&w[0]) == w[0])
            && w.iter().any(|x| BOOKABLE.contains(&x.as_str()))
            && !w
                .iter()
                .any(|x| x == "type" || x == "types" || x == "category")
    })?;
    let party = t.cols.iter().find(|c| {
        words(&c.name).iter().any(|x| PARTY.contains(&x.as_str())) && c.name != res.name
    })?;
    Some(Booking {
        from,
        to,
        res,
        party,
    })
}

/// R4: a resource is never booked twice for the same time.
fn no_overlap(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    for t in &s.tables {
        let Some(Booking {
            from,
            to,
            res,
            party,
        }) = booking_shape(t)
        else {
            continue;
        };
        let Some(pk) = pk_of(t) else { continue };
        let tn = sql.table(t);
        let (mut la, mut notes) = live_rows(sql, t, "a.");
        let (mut lb, _) = live_rows(sql, t, "b.");
        let (ba, bnotes) = bookings_only(sql, t, "a.");
        let (bb, _) = bookings_only(sql, t, "b.");
        la.extend(ba);
        lb.extend(bb);
        notes.extend(bnotes);
        // a thing booked with a capacity above 1 (a group class) takes several bookings at once
        let mut join_cap = String::new();
        let mut cap_only: Vec<String> = Vec::new();
        for c in &t.cols {
            if c.name == res.name || c.name == party.name {
                continue;
            }
            let Some((pt, pref)) = parent_of(s, t, &c.name, firsts) else {
                continue;
            };
            if let (Some(cap), Some(pr)) = (capacity_col(pt), pt.col(&pref)) {
                join_cap = format!(
                    " LEFT JOIN {pn} hydo_c ON hydo_c.{pr0} = a.{c0}",
                    pn = sql.table(pt),
                    pr0 = sql.col(pr),
                    c0 = sql.col(c)
                );
                la.push(format!("COALESCE(hydo_c.{}, 1) <= 1", sql.col(cap)));
                cap_only.push(format!(
                    "({c0} IS NULL OR {c0} IN (SELECT {pr0} FROM {pn} WHERE COALESCE({k}, 1) <= 1))",
                    c0 = sql.col(c),
                    pr0 = sql.col(pr),
                    pn = sql.table(pt),
                    k = sql.col(cap)
                ));
                notes.push(format!(
                    "only the bookings of a {} whose {} is 1 or less ({} takes several at once)",
                    pt.name, cap.name, cap.name
                ));
                break;
            }
        }
        let mut conds = la.clone();
        conds.extend(lb);
        let query = format!(
            "SELECT a.{p} AS {f1}, b.{p} AS {f2}, a.{r} FROM {tn} a JOIN {tn} b ON a.{r} = b.{r} AND a.{p} < b.{p} AND a.{fr} < b.{to} AND b.{fr} < a.{to}{join_cap}{w}",
            p = sql.col(pk),
            f1 = sql.id("first", false),
            f2 = sql.id("second", false),
            r = sql.col(res),
            fr = sql.col(from),
            to = sql.col(to),
            w = where_(&conds)
        );
        let lc: Vec<String> = la
            .iter()
            .filter(|x| !x.contains("hydo_c."))
            .map(|x| x.replace("a.", ""))
            .collect();
        // the code compares the start of one booking with the end of another (an
        // availability query)
        let code = env.compared(
            &[from.name.to_lowercase(), snake(&from.name)],
            &[to.name.to_lowercase().as_str()],
        );
        let mut evidence = vec![format!(
            "{}: {}.{} and the times {} to {}, booked by {}",
            t.at.show(),
            t.name,
            res.name,
            from.name,
            to.name,
            party.name
        )];
        if let Some(k) = &code {
            evidence.push(format!(
                "{k}: the code compares {} and {}",
                from.name, to.name
            ));
        }
        notes.insert(
            0,
            format!(
                "two rows of one {} whose times from {} to {} overlap",
                res.name, from.name, to.name
            ),
        );
        // the planted change: a copy of a booking, for the same resource and time (of a thing
        // that takes one booking at a time)
        let mut lm = lc.clone();
        lm.extend(cap_only.clone());
        let mutate = dup_row(sql, t, &[], &where_(&lm), 1);
        out.push(Promise {
            id: id_of("no_overlap", t, &res.name),
            rule: "no_overlap",
            says: format!(
                "One {} is never booked twice for the same time: no two rows of {} with the same {} overlap from {} to {}.",
                words(&res.name).into_iter().find(|w| BOOKABLE.contains(&w.as_str())).unwrap_or_default(),
                t.name,
                res.name,
                from.name,
                to.name
            ),
            confidence: if code.is_some() { "medium" } else { "low" },
            evidence,
            body: Body::Sql {
                query,
                cases: format!("SELECT count(*) FROM {tn}{}", where_(&lc)),
                mutate,
            },
            notes,
        });
    }
}

const MULTI_FLAGS: &[&str] = &[
    "multiple",
    "allow_multiple",
    "multiple_choice",
    "multi_select",
    "multiselect",
    "is_multiple",
    "allow_multiple_votes",
    "allow_multiple_answers",
    "multiple_answers",
    "multiple_votes",
    "is_multi_select",
    "multi",
];
const OWNERS: &[&str] = &[
    "user",
    "user_id",
    "owner",
    "owner_id",
    "member_id",
    "account_id",
    "voter_id",
    "customer_id",
    "participant_id",
    "profile_id",
    "author_id",
    "respondent_id",
];

/// R5: one row per owner where the parent's flag says that only one choice is allowed (a
/// single-choice poll counts one vote per user).
fn single_choice(s: &Schema, sql: &Sql, firsts: &[String], out: &mut Vec<Promise>) {
    for c in &s.tables {
        for u in &c.uniques {
            if u.cols.len() < 3 {
                continue;
            }
            let Some(owner) = u.cols.iter().find(|x| OWNERS.contains(&snake(x).as_str())) else {
                continue;
            };
            for r in &u.cols {
                if r == owner {
                    continue;
                }
                let has_flag = |p: &Table| {
                    p.cols
                        .iter()
                        .any(|x| MULTI_FLAGS.contains(&snake(&x.name).as_str()) && is_bool(x))
                };
                // the referred table, else a table keyed by the same column (`poll.noteId`
                // beside `poll_vote.noteId`, both referring to `note`)
                let Some((p, pkey)) = parent_of(s, c, r, firsts)
                    .filter(|(p, _)| has_flag(p))
                    .or_else(|| {
                        s.tables
                            .iter()
                            .find(|p| {
                                p.key() != c.key()
                                    && p.pk.len() == 1
                                    && p.pk[0].eq_ignore_ascii_case(r)
                                    && has_flag(p)
                            })
                            .map(|p| (p, p.pk[0].clone()))
                    })
                else {
                    continue;
                };
                let Some(flag) = p
                    .cols
                    .iter()
                    .find(|x| MULTI_FLAGS.contains(&snake(&x.name).as_str()) && is_bool(x))
                else {
                    // the referred table may be one step away: a table keyed by the same column
                    continue;
                };
                let (Some(oc), Some(rc), Some(pk)) = (c.col(owner), c.col(r), p.col(&pkey)) else {
                    continue;
                };
                let cn = sql.table(c);
                let pn = sql.table(p);
                let (live, notes) = live_rows(sql, c, "v.");
                let mut conds = vec![sql.falsity("p.", flag)];
                conds.extend(live);
                let rest: Vec<&String> = u.cols.iter().filter(|x| *x != owner && *x != r).collect();
                // the planted change: a second row of one owner for a single-choice parent, with
                // another choice
                let mutate = rest.first().and_then(|ch| c.col(ch)).and_then(|chc| {
                    let other = if is_int(chc) {
                        format!("{} + 1", sql.col(chc))
                    } else {
                        sql.concat(&[sql.col(chc), "'h'".into()])
                    };
                    dup_row(
                        sql,
                        c,
                        &[(chc.name.clone(), other)],
                        &format!(
                            " WHERE {r0} IN (SELECT {pk0} FROM {pn} WHERE {f})",
                            r0 = sql.col(rc),
                            pk0 = sql.col(pk),
                            f = sql.falsity("", flag)
                        ),
                        1,
                    )
                });
                out.push(Promise {
                    id: id_of("single_choice", c, owner),
                    rule: "single_choice",
                    says: format!(
                        "Where {}.{} is off, one {} has at most one row of {} for one {} (whatever its {}).",
                        p.name,
                        flag.name,
                        owner,
                        c.name,
                        r,
                        rest.iter().map(|x| x.as_str()).collect::<Vec<_>>().join(", ")
                    ),
                    confidence: "medium",
                    evidence: vec![
                        format!("{}: the unique key ({}) of {} allows one row per choice", u.at.show(), u.cols.join(", "), c.name),
                        format!("{}: the flag {}.{}", flag.at.show(), p.name, flag.name),
                    ],
                    body: Body::Sql {
                        query: format!(
                            "SELECT v.{o}, v.{r0}, count(*) AS hydo_rows FROM {cn} v JOIN {pn} p ON p.{pk} = v.{r0} WHERE {w} GROUP BY v.{o}, v.{r0} HAVING count(*) > 1",
                            o = sql.col(oc),
                            r0 = sql.col(rc),
                            pk = sql.col(pk),
                            w = and(&conds)
                        ),
                        cases: format!("SELECT count(*) FROM {cn} v JOIN {pn} p ON p.{pk} = v.{r0} WHERE {f}", pk = sql.col(pk), r0 = sql.col(rc), f = sql.falsity("p.", flag)),
                        mutate,
                    },
                    notes,
                });
                break;
            }
        }
    }
}

const STARTS: &[&str] = &[
    "start_time",
    "started_at",
    "start",
    "begin",
    "start_at",
    "starts_at",
    "begin_at",
    "begun_at",
];
const ENDS: &[&str] = &[
    "end_time",
    "ended_at",
    "stopped_at",
    "end",
    "end_at",
    "finished_at",
    "stop_time",
    "stop",
    "ends_at",
];
const OPEN_WORDS: &[&str] = &[
    "active",
    "running",
    "open",
    "concurrent",
    "simultaneous",
    "parallel",
];
const OPEN_SKIP: &[&str] = &[
    "active",
    "running",
    "open",
    "concurrent",
    "simultaneous",
    "parallel",
    "entries",
    "entry",
    "hard",
    "soft",
    "limit",
    "max",
    "maximum",
    "per",
    "user",
    "users",
    "count",
    "number",
    "allowed",
    "default",
    "config",
    "settings",
    "setting",
    "app",
    "global",
];

/// The settings that limit how many rows of something may be open at once:
/// (key, default, where). `files` are (path, text) of code and configuration.
pub fn open_settings(files: &[(String, String)]) -> Vec<(String, Option<i64>, String)> {
    let mut keys: Vec<(String, String)> = Vec::new();
    for (f, text) in files {
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with('#') || t.starts_with("//") || t.starts_with('*') {
                continue;
            }
            for tok in line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')) {
                if tok.len() > 80 || !tok.contains('.') {
                    continue;
                }
                let w: Vec<String> = tok
                    .to_lowercase()
                    .split(['.', '_'])
                    .map(str::to_string)
                    .collect();
                if w.iter().any(|x| OPEN_WORDS.contains(&x.as_str()))
                    && w.iter().any(|x| x == "limit" || x == "max")
                    && !keys.iter().any(|(k, _)| k == tok)
                {
                    keys.push((tok.to_string(), format!("{f}:{}", i + 1)));
                }
            }
        }
    }
    let mut out = Vec::new();
    for (k, at) in keys {
        let last = k.rsplit('.').next().unwrap_or(&k).to_string();
        let mut dflt = None;
        'f: for (_, text) in files {
            let lines: Vec<&str> = text.lines().collect();
            for (i, l) in lines.iter().enumerate() {
                let tl = l.trim_start();
                if tl.starts_with('#')
                    || tl.starts_with("//")
                    || !has_word(&l.to_lowercase(), &last.to_lowercase())
                {
                    continue;
                }
                for l2 in lines.iter().skip(i).take(4) {
                    let low = l2.to_lowercase();
                    for pat in [
                        "defaultvalue(",
                        "default(",
                        "default:",
                        "default =",
                        "default=",
                        "=> ",
                        ": ",
                    ] {
                        if let Some(p) = low.find(pat) {
                            let num: String = low[p + pat.len()..]
                                .trim_start()
                                .chars()
                                .take_while(|c| c.is_ascii_digit())
                                .collect();
                            if let Ok(n) = num.parse::<i64>() {
                                if n > 0 && n < 1000 {
                                    dflt = Some(n);
                                    break 'f;
                                }
                            }
                        }
                    }
                }
            }
        }
        out.push((k, dflt, at));
    }
    out
}

/// R6: an owner has no more open rows (a start and no end yet) than a setting allows.
fn open_limit(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    let settings_table = s.tables.iter().find(|t| {
        let n: Vec<String> = t.cols.iter().map(|c| snake(&c.name)).collect();
        n.len() <= 5
            && n.iter().any(|x| {
                matches!(
                    x.as_str(),
                    "name" | "key" | "config_key" | "setting" | "option_name"
                )
            })
            && n.iter()
                .any(|x| matches!(x.as_str(), "value" | "config_value" | "option_value"))
            && !n.iter().any(|x| x == "user_id" || x == "user")
    });
    for t in &s.tables {
        let Some(st) = t
            .cols
            .iter()
            .find(|c| STARTS.contains(&snake(&c.name).as_str()))
        else {
            continue;
        };
        let Some(en) = t
            .cols
            .iter()
            .find(|c| ENDS.contains(&snake(&c.name).as_str()) && c.nullable)
        else {
            continue;
        };
        let Some(owner) = t
            .cols
            .iter()
            .find(|c| OWNERS.contains(&snake(&c.name).as_str()))
        else {
            continue;
        };
        let tw: Vec<String> = bare_words(t, firsts).iter().map(|w| singular(w)).collect();
        let Some((key, dflt, at)) = env.settings.iter().find(|(k, _, _)| {
            k.to_lowercase()
                .split(['.', '_'])
                .filter(|w| w.len() >= 4 && !OPEN_SKIP.contains(w))
                .any(|w| tw.contains(&singular(w)))
        }) else {
            continue;
        };
        let n = dflt.unwrap_or(1);
        let tn = sql.table(t);
        let limit = match settings_table {
            Some(cfg) => {
                let name = cfg
                    .cols
                    .iter()
                    .find(|c| {
                        matches!(
                            snake(&c.name).as_str(),
                            "name" | "key" | "config_key" | "setting" | "option_name"
                        )
                    })
                    .expect("found above");
                let value = cfg
                    .cols
                    .iter()
                    .find(|c| {
                        matches!(
                            snake(&c.name).as_str(),
                            "value" | "config_value" | "option_value"
                        )
                    })
                    .expect("found above");
                let int = sql.int();
                format!(
                    "COALESCE((SELECT CAST({v} AS {int}) FROM {cfg} WHERE {k} = '{key}'), {n})",
                    v = sql.col(value),
                    cfg = sql.table(cfg),
                    k = sql.col(name)
                )
            }
            None => n.to_string(),
        };
        let (live, mut notes) = live_rows(sql, t, "");
        let live_only = live.clone();
        let mut conds = vec![format!("{} IS NULL", sql.col(en))];
        conds.extend(live);
        notes.insert(0, format!("an open row has no {}", en.name));
        if settings_table.is_some() {
            notes.push(format!(
                "the setting's value in the database wins over its default {n}"
            ));
        }
        out.push(Promise {
            id: id_of("open_limit", t, &owner.name),
            rule: "open_limit",
            says: format!(
                "One {} never has more open rows of {} (a {} and no {} yet) than the setting {} allows ({} by default).",
                owner.name, t.name, st.name, en.name, key, n
            ),
            confidence: if dflt.is_some() { "high" } else { "low" },
            evidence: vec![
                format!("{at}: the setting {key}{}", dflt.map(|d| format!(", default {d}")).unwrap_or_default()),
                format!("{}: {}.{} may stay empty while a row is open", en.at.show(), t.name, en.name),
            ],
            body: Body::Sql {
                query: format!(
                    "SELECT {o}, count(*) AS hydo_open FROM {tn} WHERE {w} GROUP BY {o} HAVING count(*) > {limit}",
                    o = sql.col(owner),
                    w = and(&conds)
                ),
                cases: format!("SELECT count(*) FROM {tn}"),
                // the planted change: one more open row than the default allows, for one owner
                mutate: dup_row(
                    sql,
                    t,
                    &[(en.name.clone(), "NULL".into())],
                    &where_(&live_only),
                    (n as usize).clamp(1, 20) + 1,
                ),
            },
            notes,
        });
    }
}

const SIZE_COLS: &[&str] = &[
    "size",
    "file_size",
    "filesize",
    "size_bytes",
    "byte_size",
    "bytes",
    "original_size",
    "content_length",
    "size_in_bytes",
    "filesize_bytes",
];
const KEY_COLS: &[&str] = &[
    "path",
    "file_path",
    "filepath",
    "storage_key",
    "storage_path",
    "original_storage_key",
    "file_key",
    "disk_name",
    "stored_name",
    "file_name",
    "filename",
    "name",
    "key",
    "object_key",
    "location",
    "file",
];
const FILE_TABLE: &[&str] = &[
    "file",
    "files",
    "upload",
    "uploads",
    "document",
    "documents",
    "attachment",
    "attachments",
    "media",
    "asset",
    "assets",
    "blob",
    "blobs",
    "image",
    "images",
    "photo",
    "photos",
    "object",
    "objects",
    "avatar",
    "avatars",
];
const FILE_DIRS: &[&str] = &[
    "upload",
    "uploads",
    "file",
    "files",
    "media",
    "storage",
    "data",
    "documents",
    "attachments",
    "blobs",
    "assets",
    "app-data",
    "content",
    "public",
];

/// R7: a stored file has the size that its row says.
fn file_size(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    let dirs: Vec<&(String, String, String)> = env
        .dirs
        .iter()
        .filter(|(_, _, dst)| {
            dst.to_lowercase()
                .split(['/', '_', '.'])
                .any(|w| FILE_DIRS.contains(&w))
        })
        .collect();
    if dirs.is_empty() {
        return;
    }
    for t in &s.tables {
        let tw = bare_words(t, firsts);
        if !tw.iter().any(|w| FILE_TABLE.contains(&w.as_str())) {
            continue;
        }
        let Some(size) = t
            .cols
            .iter()
            .find(|c| SIZE_COLS.contains(&snake(&c.name).as_str()) && is_int(c))
        else {
            continue;
        };
        let Some(key) = KEY_COLS
            .iter()
            .find_map(|k| t.cols.iter().find(|c| snake(&c.name) == *k && is_text(c)))
        else {
            continue;
        };
        let tn = sql.table(t);
        let (mut live, mut notes) = live_rows(sql, t, "");
        if let Some(e) = t
            .cols
            .iter()
            .find(|c| snake(&c.name).contains("encrypt") && c.nullable)
        {
            live.push(format!("{} IS NULL", sql.col(e)));
            notes.push(format!("not the encrypted files ({} is set)", e.name));
        }
        live.push(format!("{} IS NOT NULL", sql.col(key)));
        let first = if sql.pg {
            sql.text(&sql.col(size))
        } else {
            sql.col(size)
        };
        let row = sql.concat(&[first, "' '".into(), sql.col(key)]);
        let q = format!("SELECT {row} AS r FROM {tn}{}", where_(&live));
        // the rows as `<size> <key>` lines: a client's rows as they are, hydo-sql's records
        // (`{"r":"..."}`) unwrapped
        let unwrap = "sed -n 's/^{\"r\":\"\\(.*\\)\"}$/\\1/p'".to_string();
        let (fetch, filter) = match (&env.in_service, &env.store) {
            (Some(cmd), _) => (format!("{cmd} {}", super::sq(&q)), "cat".to_string()),
            (None, Some(st)) => (
                format!("hydo-sql read sql {} {}", super::sq(st), super::sq(&q)),
                unwrap,
            ),
            // no database that the guest reaches yet: the first endpoint of a helper_sql.conf that
            // a person writes (the proposal is listed, not written as a check)
            (None, None) => (
                format!(
                    "hydo-sql read sql \"$(sed -n 's/^endpoint \\([^ ]*\\).*/\\1/p' /hydo/workload/helper_sql.conf | head -n 1)\" {}",
                    super::sq(&q)
                ),
                unwrap,
            ),
        };
        let mut dlist: Vec<String> = Vec::new();
        for d in &dirs {
            if !dlist.contains(&d.1) {
                dlist.push(d.1.clone());
            }
        }
        let run = file_check_script(&fetch, &filter, &dlist);
        let cases = format!("{fetch} 2>/dev/null | {filter} | grep -c .",);
        let mutate = file_mutate_script(&fetch, &filter, &dlist);
        notes.insert(0, format!("the files under {}", dlist.join(", ")));
        out.push(Promise {
            id: id_of("file_size", t, &size.name),
            rule: "file_size",
            says: format!(
                "Every file that a row of {} names ({}) is there with the size that its {} says.",
                t.name, key.name, size.name
            ),
            confidence: "medium",
            evidence: vec![
                format!(
                    "{}: {}.{} and {}.{}",
                    size.at.show(),
                    t.name,
                    size.name,
                    t.name,
                    key.name
                ),
                format!(
                    "the service {} keeps its files in {} (the guest's {})",
                    dirs[0].0, dirs[0].2, dirs[0].1
                ),
            ],
            body: Body::Command {
                run,
                cases: Some(cases),
                mutate: Some(mutate),
            },
            notes,
        });
    }
}

/// The planted change of R7: one byte more in the first file that a row names.
pub fn file_mutate_script(fetch: &str, filter: &str, dirs: &[String]) -> String {
    format!(
        "{fetch} 2>/dev/null | {filter} | while IFS= read -r r; do
  key=${{r#* }}
  for d in {dirs}; do
    f=''; if [ -f \"$d/$key\" ]; then f=\"$d/$key\"; else f=$(find \"$d\" -type f -name \"${{key##*/}}\" 2>/dev/null | head -n 1); fi
    if [ -n \"$f\" ]; then printf x >> \"$f\" && echo \"one byte more in $f\"; exit 0; fi
  done
done",
        dirs = dirs.iter().map(|d| super::sq(d)).collect::<Vec<_>>().join(" ")
    )
}

/// The shell check of R7: each row (`<size> <key>`) and its file under one of `dirs`, found by
/// the key as a path or by its last part.
pub fn file_check_script(fetch: &str, filter: &str, dirs: &[String]) -> String {
    format!(
        "raw=$({fetch} 2>/tmp/hydo-promise.err) || {{ cat /tmp/hydo-promise.err; echo \"cannot read the rows of the database\"; exit 2; }}
rows=$(printf '%s\\n' \"$raw\" | {filter})
total=0; found=0; bad=0; missing=0; said=''
while IFS= read -r r; do
  [ -n \"$r\" ] || continue
  size=${{r%% *}}; key=${{r#* }}
  total=$((total + 1)); f=''
  for d in {dirs}; do
    if [ -f \"$d/$key\" ]; then f=\"$d/$key\"; break; fi
    g=$(find \"$d\" -type f -name \"${{key##*/}}\" 2>/dev/null | head -n 1)
    if [ -n \"$g\" ]; then f=$g; break; fi
  done
  if [ -z \"$f\" ]; then missing=$((missing + 1)); [ $missing -le 3 ] && said=\"$said; $key: no file\"; continue; fi
  found=$((found + 1)); have=$(wc -c < \"$f\"); have=$((have + 0))
  if [ \"$have\" != \"$size\" ]; then bad=$((bad + 1)); [ $bad -le 5 ] && said=\"$said; $key: $have bytes, its row says $size\"; fi
done <<HYDO_ROWS
$rows
HYDO_ROWS
echo \"$total rows, $found files found, $bad with another size, $missing without a file$said\"
[ $bad -gt 0 ] && exit 1
[ $missing -gt 0 ] && [ $found -gt 0 ] && exit 1
# no file of any row in these folders: the app keeps its files elsewhere, and the promise does not
# fit them (a power cut that loses every file shows as files with 0 bytes or rows without a file
# beside files that are there)
[ $total -gt 0 ] && [ $found -eq 0 ] && echo \"no file that a row names is in these folders: this promise does not fit where the app keeps its files\"
exit 0",
        dirs = dirs.iter().map(|d| super::sq(d)).collect::<Vec<_>>().join(" ")
    )
}

/// R8: the lock of an idempotency record is released when its request ends, so a retry with the
/// same key gets the first answer instead of a refusal.
fn idempotency_lock(s: &Schema, sql: &Sql, out: &mut Vec<Promise>) {
    for t in &s.tables {
        let Some(key) = t.cols.iter().find(|c| snake(&c.name).contains("idempoten")) else {
            continue;
        };
        let Some(lock) = t.cols.iter().find(|c| {
            matches!(
                snake(&c.name).as_str(),
                "locked"
                    | "locked_at"
                    | "lock"
                    | "is_locked"
                    | "locked_until"
                    | "lock_expires_at"
                    | "in_progress"
                    | "processing"
                    | "locked_by"
            ) && c.nullable
        }) else {
            continue;
        };
        let Some(pk) = pk_of(t) else { continue };
        let tn = sql.table(t);
        let held = if is_bool(lock) {
            sql.truth("", lock)
        } else {
            format!("{} IS NOT NULL", sql.col(lock))
        };
        out.push(Promise {
            id: id_of("idempotency_lock", t, &lock.name),
            rule: "idempotency_lock",
            says: format!(
                "After the requests end, no idempotency record of {} stays locked ({}): a retry with the same {} gets the first answer, not a refusal.",
                t.name, lock.name, key.name
            ),
            confidence: "medium",
            evidence: vec![format!("{}: {}.{} beside the key {}", lock.at.show(), t.name, lock.name, key.name)],
            body: Body::Sql {
                query: format!("SELECT {p}, {k}, {l} FROM {tn} WHERE {held}", p = sql.col(pk), k = sql.col(key), l = sql.col(lock)),
                cases: format!("SELECT count(*) FROM {tn}"),
                mutate: Some(format!(
                    "UPDATE {tn} SET {l} = {v} WHERE {f}",
                    l = sql.col(lock),
                    v = held_value(sql, lock),
                    f = sql.first_row(&tn, &sql.col(pk), "")
                )),
            },
            notes: vec!["it may take up to the check's time to come true: a request may still end".into()],
        });
    }
}

// ---------------------------------------------------------------- planted changes

/// A new value for a copy of a key column: a new uuid, the text with `h` (and the copy's
/// number) added, or the number past the table's largest.
fn fresh(sql: &Sql, tn: &str, c: &Col, n: &str) -> Option<String> {
    let col = sql.col(c);
    if c.ty == "uuid" {
        return Some(if sql.pg {
            "gen_random_uuid()".into()
        } else if sql.lite {
            "lower(hex(randomblob(16)))".into()
        } else {
            "UUID()".into()
        });
    }
    if is_int(c) {
        return Some(format!(
            "{col} + {n} + (SELECT hydo_m FROM (SELECT max({col}) AS hydo_m FROM {tn}) hydo_y)"
        ));
    }
    if is_text(c) {
        let first = if sql.pg { sql.text(&col) } else { col };
        return Some(sql.concat(&[first, "'h'".into(), n.to_string()]));
    }
    None
}

/// A planted change that copies the first row of `t` among those of `w` (`copies` times), with
/// `overrides` (column, expression) in the copies. A key column gets a new value; a column that
/// the database fills (an auto-increment key) is left to it.
pub fn dup_row(
    sql: &Sql,
    t: &Table,
    overrides: &[(String, String)],
    w: &str,
    copies: usize,
) -> Option<String> {
    let tn = sql.table(t);
    let pk = pk_of(t)?;
    let n = if copies > 1 { "hydo_n.n" } else { "1" };
    let mut cols = Vec::new();
    let mut exprs = Vec::new();
    for c in &t.cols {
        if let Some((_, e)) = overrides
            .iter()
            .find(|(o, _)| o.eq_ignore_ascii_case(&c.name))
        {
            cols.push(sql.col(c));
            exprs.push(e.clone());
            continue;
        }
        let key = t.pk.iter().any(|p| p.eq_ignore_ascii_case(&c.name))
            || t.uniques.iter().any(|u| {
                u.pred.is_none() && u.cols.len() == 1 && u.cols[0].eq_ignore_ascii_case(&c.name)
            });
        if key {
            if c.has_default && (is_int(c) || c.ty.contains("serial")) {
                continue;
            }
            cols.push(sql.col(c));
            exprs.push(fresh(sql, &tn, c, n)?);
            continue;
        }
        cols.push(sql.col(c));
        exprs.push(sql.col(c));
    }
    let from = if copies > 1 {
        let nums: Vec<String> = (1..=copies).map(|i| format!("SELECT {i} AS n")).collect();
        format!("{tn} CROSS JOIN ({}) hydo_n", nums.join(" UNION ALL "))
    } else {
        tn.clone()
    };
    Some(format!(
        "INSERT INTO {tn} ({}) SELECT {} FROM {from} WHERE {}",
        cols.join(", "),
        exprs.join(", "),
        sql.first_row(&tn, &sql.col(pk), w)
    ))
}

/// A value that sets a lock: true, now, or a word.
fn held_value(sql: &Sql, c: &Col) -> String {
    if is_bool(c) {
        if sql.pg && c.ty.contains("bool") {
            "TRUE".into()
        } else {
            "1".into()
        }
    } else if is_time(c) {
        "CURRENT_TIMESTAMP".into()
    } else if is_int(c) {
        "1".into()
    } else {
        "'hydo'".into()
    }
}

// ---------------------------------------------------------------- bookings

/// Flags of a row of a booking table that is no booking: a time when the resource is blocked.
const NOT_A_BOOKING_FLAGS: &[&str] = &[
    "unavailability",
    "unavailable",
    "unavailabilities",
    "blocked",
    "block",
    "break",
    "absence",
    "holiday",
    "closed",
    "blackout",
];

/// The rows of a booking table that are no bookings (`is_unavailability`), left out.
fn bookings_only(sql: &Sql, t: &Table, alias: &str) -> (Vec<String>, Vec<String>) {
    let mut conds = Vec::new();
    let mut notes = Vec::new();
    for c in &t.cols {
        let w = words(&c.name);
        if is_bool(c) && w.iter().any(|x| NOT_A_BOOKING_FLAGS.contains(&x.as_str())) {
            conds.push(sql.falsity(alias, c));
            notes.push(format!(
                "not the rows that block the resource ({} is set)",
                c.name
            ));
        }
    }
    (conds, notes)
}

/// Words of a column that hold how many bookings a thing takes at once.
const CAPACITY_WORDS: &[&str] = &[
    "capacity",
    "attendants",
    "attendees",
    "participants",
    "seats",
    "places",
    "spots",
    "slots",
    "persons",
    "people",
    "guests",
];

/// A column of `p` that says how many bookings it takes at once (`attendants_number`,
/// `capacity`, `max_participants`).
fn capacity_col(p: &Table) -> Option<&Col> {
    p.cols.iter().find(|c| {
        let w = words(&c.name);
        is_int(c)
            && w.iter().any(|x| CAPACITY_WORDS.contains(&x.as_str()))
            && !w.iter().any(|x| {
                matches!(
                    x.as_str(),
                    "min" | "minimum" | "booked" | "used" | "taken" | "sold" | "left" | "remaining"
                )
            })
    })
}

/// The table of the resource that a booking's column names: the table it refers to, else a
/// table named for it with a generic word after (`room_information`, `room_info`).
fn resource_table<'a>(
    s: &'a Schema,
    t: &Table,
    col: &str,
    firsts: &[String],
) -> Option<(&'a Table, String)> {
    if let Some(x) = parent_of(s, t, col, firsts) {
        return Some(x);
    }
    let w: Vec<String> = words(col).into_iter().filter(|x| x != "id").collect();
    let base = singular(&w.join("_"));
    if base.is_empty() {
        return None;
    }
    let generic = [
        "information",
        "info",
        "infos",
        "detail",
        "details",
        "data",
        "record",
        "records",
        "list",
        "master",
        "inventory",
    ];
    let p = s.tables.iter().find(|p| {
        let bw = bare_words(p, firsts);
        p.key() != t.key()
            && bw.len() == 2
            && singular(&bw[0]) == base
            && generic.contains(&bw[1].as_str())
    })?;
    let r = pk_of(p)?.name.clone();
    Some((p, r))
}

// ---------------------------------------------------------------- R9: a limit of a group

/// Names of a table that holds a capacity shared by a group of things (a quota of tickets).
const GROUP_TABLES: &[&str] = &[
    "quota",
    "quotas",
    "capacity",
    "capacities",
    "allotment",
    "allotments",
    "allocation",
    "allocations",
    "contingent",
    "contingents",
    "pool",
    "pools",
];
/// Names of the column of such a table that holds the capacity.
const GROUP_SIZES: &[&str] = &[
    "size", "capacity", "amount", "total", "limit", "max", "maximum", "quantity", "seats",
    "places", "slots",
];

/// A column that refers to a table, with the table and the column that it refers to.
type Ref<'a> = (&'a Col, &'a Table, String);

/// Tables of a sale or a booking, whose rows take from a capacity.
const SALES: &[&str] = &[
    "order",
    "booking",
    "reservation",
    "purchase",
    "sale",
    "registration",
    "enrollment",
    "subscription",
    "checkout",
];

/// The other side of a table of pairs (`quota_items`: a quota and an item): its columns that
/// refer to `p`, and to another table.
fn pair_table<'a>(
    s: &'a Schema,
    j: &'a Table,
    p: &Table,
    firsts: &[String],
) -> Option<(&'a Col, Vec<Ref<'a>>)> {
    let pk = pk_of(j).map(|c| c.name.to_lowercase());
    let refs: Vec<(&Col, &Table, String)> = j
        .cols
        .iter()
        .filter(|c| Some(c.name.to_lowercase()) != pk || j.pk.len() > 1)
        .filter_map(|c| parent_of(s, j, &c.name, firsts).map(|(t, r)| (c, t, r)))
        .collect();
    let to_p: Vec<&(&Col, &Table, String)> =
        refs.iter().filter(|(_, t, _)| t.key() == p.key()).collect();
    let others: Vec<(&Col, &Table, String)> = refs
        .iter()
        .filter(|(_, t, _)| t.key() != p.key() && t.key() != j.key())
        .cloned()
        .collect();
    // a table of pairs holds little besides the pair: its key, times, an order
    let extra = j
        .cols
        .iter()
        .filter(|c| !refs.iter().any(|(r, _, _)| r.name == c.name))
        .filter(|c| {
            !is_time(c)
                && !matches!(
                    snake(&c.name).as_str(),
                    "id" | "position" | "sort" | "sort_order" | "ordering"
                )
        })
        .count();
    // a pair: one column to p and one to another table
    if to_p.len() != 1 || others.len() != 1 || refs.len() != 2 || extra > 1 {
        return None;
    }
    Some((to_p[0].0, others))
}

/// R9: a capacity held on a table of a group (a quota) bounds the rows that reach it through a
/// table of pairs (the order positions of the quota's items).
fn group_limit(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    for p in &s.tables {
        let pw = bare_words(p, firsts);
        let named_group = pw.iter().any(|w| GROUP_TABLES.contains(&w.as_str()));
        let Some(lim) = p.cols.iter().find(|c| {
            // a counter of what is used (`used_capacity`) is no limit
            let counter = words(&c.name).iter().any(|w| {
                USED_WORDS.contains(&w.as_str())
                    || matches!(w.as_str(), "left" | "remaining" | "available")
            });
            is_int(c)
                && !counter
                && (named_group && GROUP_SIZES.contains(&snake(&c.name).as_str())
                    || limit_of(&c.name).is_some_and(|w| !w.is_empty()))
        }) else {
            continue;
        };
        let Some(ppk) = pk_of(p) else { continue };
        for j in &s.tables {
            if j.key() == p.key() {
                continue;
            }
            let Some((jp, others)) = pair_table(s, j, p, firsts) else {
                continue;
            };
            for (jx, x, xref) in &others {
                // the counted rows: rows of an order (a party) that refer to x
                let mut cands: Vec<(&Table, &Col, &Table, &Col, String, usize)> = Vec::new();
                for c in &s.tables {
                    if [p.key(), j.key(), x.key()].contains(&c.key()) {
                        continue;
                    }
                    let cw = bare_words(c, firsts);
                    if cw.iter().any(|w| {
                        NOT_BOOKING.contains(&w.as_str()) || LEDGER_WORDS.contains(&w.as_str())
                    }) {
                        continue;
                    }
                    let Some(cx) = c.cols.iter().find(|col| {
                        parent_of(s, c, &col.name, firsts).is_some_and(|(t, _)| t.key() == x.key())
                    }) else {
                        continue;
                    };
                    let Some((cq, q, qref)) = c.cols.iter().find_map(|col| {
                        let (t, r) = parent_of(s, c, &col.name, firsts)?;
                        let qw = bare_words(t, firsts);
                        (t.key() != x.key()
                            && t.key() != p.key()
                            && t.key() != c.key()
                            && qw.len() == 1
                            && SALES.contains(&singular(&qw[0]).as_str()))
                        .then_some((col, t, r))
                    }) else {
                        continue;
                    };
                    // a row named for its party ranks first (`orderposition` of `order`)
                    let qn = singular(&bare_words(q, firsts).join("_"));
                    let rank = if snake(&c.name).contains(&qn) { 0 } else { 1 };
                    cands.push((c, cx, q, cq, qref, rank));
                }
                cands.sort_by_key(|x| x.5);
                let Some(&(c, cx, q, cq, ref qref, rank)) = cands.first() else {
                    continue;
                };
                if rank == 1 && cands.len() > 1 {
                    continue;
                }
                let Some(qk) = q.col(qref) else { continue };
                let _ = xref;
                let pn = sql.table(p);
                let jn = sql.table(j);
                let cn = sql.table(c);
                let qn = sql.table(q);
                let (mut conds, mut notes) = live_rows(sql, c, "c.");
                let (ql, qnotes) = live_rows(sql, q, "o.");
                conds.extend(ql);
                notes.extend(qnotes.into_iter().map(|n| format!("{n} ({})", q.name)));
                let lim_set = if lim.nullable {
                    format!("p.{} IS NOT NULL", sql.col(lim))
                } else {
                    format!("p.{} > 0", sql.col(lim))
                };
                // the group's scope: a column of p and one of the counted rows that refer to the
                // same table (a quota of one date counts the positions of that date)
                let mut scope = Vec::new();
                for pc in &p.cols {
                    let Some((pt, _)) = parent_of(s, p, &pc.name, firsts) else {
                        continue;
                    };
                    if let Some(cc) = c.cols.iter().find(|col| {
                        parent_of(s, c, &col.name, firsts).is_some_and(|(t, _)| t.key() == pt.key())
                    }) {
                        scope.push(format!(
                            "(p.{a} IS NULL OR p.{a} = c.{b})",
                            a = sql.col(pc),
                            b = sql.col(cc)
                        ));
                        notes.push(format!(
                            "a row of {} with {} counts only the rows of the same {}",
                            p.name, pc.name, cc.name
                        ));
                    }
                }
                // the group's other pairs: a counted row that names one of those things counts
                // only when the group lists it (a quota of some variations of an item)
                for j2 in &s.tables {
                    if j2.key() == j.key() {
                        continue;
                    }
                    let Some((j2p, o2)) = pair_table(s, j2, p, firsts) else {
                        continue;
                    };
                    for (j2y, y, _) in &o2 {
                        if let Some(cy) = c.cols.iter().find(|col| {
                            col.nullable
                                && parent_of(s, c, &col.name, firsts)
                                    .is_some_and(|(t, _)| t.key() == y.key())
                        }) {
                            scope.push(format!(
                                "(c.{cy} IS NULL OR c.{cy} IN (SELECT {y0} FROM {j2n} WHERE {p0} = p.{pk}))",
                                cy = sql.col(cy),
                                y0 = sql.col(j2y),
                                j2n = sql.table(j2),
                                p0 = sql.col(j2p),
                                pk = sql.col(ppk)
                            ));
                            notes.push(format!(
                                "a row with {} counts only when {} lists it",
                                cy.name, j2.name
                            ));
                        }
                    }
                }
                let joins = format!(
                    "{pn} p JOIN {jn} j ON j.{jp0} = p.{pk} JOIN {cn} c ON c.{cx0} = j.{jx0} JOIN {qn} o ON o.{qk0} = c.{cq0}",
                    jp0 = sql.col(jp),
                    pk = sql.col(ppk),
                    cx0 = sql.col(cx),
                    jx0 = sql.col(jx),
                    qk0 = sql.col(qk),
                    cq0 = sql.col(cq)
                );
                let mut all = vec![lim_set.clone()];
                all.extend(conds.clone());
                all.extend(scope.clone());
                // a row of an order with a quantity counts its quantity
                let qty = c.cols.iter().find(|x| {
                    is_int(x)
                        && matches!(
                            snake(&x.name).as_str(),
                            "quantity" | "qty" | "count" | "seats" | "tickets"
                        )
                });
                let counted = match qty {
                    Some(q) => {
                        notes.push(format!("each row of {} counts its {}", c.name, q.name));
                        format!("COALESCE(sum(c.{}), 0)", sql.col(q))
                    }
                    None => "count(*)".to_string(),
                };
                let query = format!(
                    "SELECT p.{pk} AS {pa}, p.{l} AS hydo_limit, {counted} AS hydo_rows FROM {joins} WHERE {w} GROUP BY p.{pk}, p.{l} HAVING {counted} > p.{l}",
                    pk = sql.col(ppk),
                    pa = sql.id("parent", false),
                    l = sql.col(lim),
                    w = and(&all)
                );
                let mut two = conds.clone();
                two.extend(scope.clone());
                let mutate = format!(
                    "UPDATE {pn} SET {l} = 1 WHERE {pk} IN (SELECT hydo_ref FROM (SELECT p.{pk} AS hydo_ref FROM {joins}{w} GROUP BY p.{pk} HAVING count(*) >= 2) hydo_x)",
                    l = sql.col(lim),
                    pk = sql.col(ppk),
                    w = where_(&two)
                );
                let code = env.compared(
                    &[lim.name.to_lowercase(), snake(&lim.name)],
                    &[
                        "count", "len(", ".length", "size(", "total", "number", "sum(",
                    ],
                );
                let mut evidence = vec![
                    format!(
                        "{}: the column {}.{} ({})",
                        lim.at.show(),
                        p.name,
                        lim.name,
                        lim.ty
                    ),
                    format!(
                        "{}: {} pairs {} with {}",
                        j.at.show(),
                        j.name,
                        p.name,
                        x.name
                    ),
                    format!(
                        "{}: {}.{} refers to {}, and {}.{} to {}",
                        cx.at.show(),
                        c.name,
                        cx.name,
                        x.name,
                        c.name,
                        cq.name,
                        q.name
                    ),
                ];
                if let Some(k) = &code {
                    evidence.push(format!("{k}: the code compares {} with a count", lim.name));
                }
                notes.insert(
                    0,
                    format!("only where {lim_set}", lim_set = lim_set.replace("p.", "")),
                );
                out.push(Promise {
                    id: id_of("group_limit", p, &format!("{}_{}", lim.name, c.name)),
                    rule: "group_limit",
                    says: format!(
                        "A row of {} never counts more rows of {} than its {}: the rows of {} that are not cancelled, of the {} that {} lists for it.",
                        p.name, c.name, lim.name, c.name, x.name, j.name
                    ),
                    confidence: if named_group || code.is_some() { "medium" } else { "low" },
                    evidence,
                    body: Body::Sql {
                        query,
                        cases: format!("SELECT count(*) FROM {pn} p WHERE {lim_set}"),
                        mutate: Some(mutate),
                    },
                    notes,
                });
            }
        }
    }
}

// ---------------------------------------------------------------- R10: a pool of resources

/// Words of a column that names the kind of a resource (a room type).
const KIND_WORDS: &[&str] = &[
    "type", "category", "class", "kind", "product", "plan", "model", "tier", "group",
];

/// R10: at no time does a group of resources hold more bookings than it has resources (a night
/// of a room type holds no more bookings than the type has rooms).
fn pool_limit(s: &Schema, sql: &Sql, env: &Env, firsts: &[String], out: &mut Vec<Promise>) {
    for t in &s.tables {
        let Some(b) = booking_shape(t) else { continue };
        let Some((rm, _)) = resource_table(s, t, &b.res.name, firsts) else {
            continue;
        };
        if rm.key() == t.key() {
            continue;
        }
        // the group: an id column that the booking and the resource both have
        let mut groups: Vec<&Col> = t
            .cols
            .iter()
            .filter(|c| {
                let w = words(&c.name);
                c.name != b.res.name
                    && c.name != b.party.name
                    && w.contains(&"id".to_string())
                    && w.len() > 1
                    && rm.col(&c.name).is_some()
                    && !rm.pk.iter().any(|p| p.eq_ignore_ascii_case(&c.name))
            })
            .collect();
        groups.sort_by_key(|c| {
            !words(&c.name)
                .iter()
                .any(|w| KIND_WORDS.contains(&w.as_str()))
        });
        let Some(g) = groups.first().copied() else {
            continue;
        };
        let Some(rg) = rm.col(&g.name) else { continue };
        let Some(pk) = pk_of(t) else { continue };
        let tn = sql.table(t);
        let rn = sql.table(rm);
        let (mut la, mut notes) = live_rows(sql, t, "a.");
        let (lb, _) = live_rows(sql, t, "b.");
        let (ba, bnotes) = bookings_only(sql, t, "a.");
        let (bb, _) = bookings_only(sql, t, "b.");
        let (lr, rnotes) = live_rows(sql, rm, "r.");
        la.extend(ba);
        notes.extend(bnotes);
        let mut conds = la.clone();
        conds.extend(lb);
        conds.extend(bb);
        let mut rconds = vec![format!("r.{} = a.{}", sql.col(rg), sql.col(g))];
        rconds.extend(lr);
        notes.extend(rnotes.into_iter().map(|n| format!("{n} ({})", rm.name)));
        let query = format!(
            "SELECT a.{p} AS {f1}, a.{g0}, count(*) AS hydo_rows FROM {tn} a JOIN {tn} b ON b.{g0} = a.{g0} AND b.{fr} <= a.{fr} AND a.{fr} < b.{to}{w} GROUP BY a.{p}, a.{g0} HAVING count(*) > (SELECT count(*) FROM {rn} r WHERE {rw})",
            p = sql.col(pk),
            f1 = sql.id("booking", false),
            g0 = sql.col(g),
            fr = sql.col(b.from),
            to = sql.col(b.to),
            w = where_(&conds),
            rw = and(&rconds)
        );
        let lc: Vec<String> = la.iter().map(|x| x.replace("a.", "")).collect();
        // the planted change: the resources of one group move to another group
        let mutate = Some(format!(
            "UPDATE {rn} SET {rg0} = {rg0} + 1000000007 WHERE {rg0} IN (SELECT hydo_g FROM (SELECT min({g0}) AS hydo_g FROM {tn}{w}) hydo_x)",
            rg0 = sql.col(rg),
            g0 = sql.col(g),
            w = where_(&lc)
        ));
        let code = env.compared(
            &[b.from.name.to_lowercase(), snake(&b.from.name)],
            &[b.to.name.to_lowercase().as_str()],
        );
        notes.insert(
            0,
            format!(
                "at the start of each booking, the bookings of its {} that cover that time, against the rows of {} with that {}",
                g.name, rm.name, rg.name
            ),
        );
        let mut evidence = vec![
            format!(
                "{}: {}.{} and the times {} to {}, of a {}",
                t.at.show(),
                t.name,
                b.res.name,
                b.from.name,
                b.to.name,
                g.name
            ),
            format!(
                "{}: {} holds the resources, each of one {}",
                rm.at.show(),
                rm.name,
                rg.name
            ),
        ];
        if let Some(k) = &code {
            evidence.push(format!(
                "{k}: the code compares {} and {}",
                b.from.name, b.to.name
            ));
        }
        out.push(Promise {
            id: id_of("pool_limit", t, &g.name),
            rule: "pool_limit",
            says: format!(
                "At no time does one {} hold more bookings of {} than it has rows of {}.",
                g.name, t.name, rm.name
            ),
            confidence: if code.is_some() { "medium" } else { "low" },
            evidence,
            body: Body::Sql {
                query,
                cases: format!("SELECT count(*) FROM {tn}{}", where_(&lc)),
                mutate,
            },
            notes,
        });
    }
}

// ---------------------------------------------------------------- R11: counts in an array

/// Names of an array column that holds counts, one per choice.
const COUNT_ARRAYS: &[&str] = &[
    "votes",
    "counts",
    "tallies",
    "tally",
    "results",
    "answers_count",
    "vote_counts",
];
/// Names of the column of a row that says which choice it is.
const CHOICE_COLS: &[&str] = &["choice", "option", "answer", "choice_index", "option_index"];

/// R11: the counts that a row keeps in an array (a poll's votes, one per choice) never sum to
/// more than the rows that they count, and where the parent's flag says one choice, to more than
/// the owners of those rows.
fn array_count(s: &Schema, sql: &Sql, firsts: &[String], out: &mut Vec<Promise>) {
    if !sql.pg {
        return;
    }
    for p in &s.tables {
        let Some(a) = p.cols.iter().find(|c| {
            let n = snake(&c.name);
            (c.array && is_int(c) || c.ty.starts_with("json")) && COUNT_ARRAYS.contains(&n.as_str())
        }) else {
            continue;
        };
        let Some(ppk) = p.pk.first().and_then(|k| p.col(k)).or_else(|| p.col("id")) else {
            continue;
        };
        // the rows it counts: a table that refers to p, with a choice and an owner
        for c in &s.tables {
            if c.key() == p.key() {
                continue;
            }
            let Some(cr) = c.cols.iter().find(|col| {
                parent_of(s, c, &col.name, firsts).is_some_and(|(t, _)| t.key() == p.key())
                    || col.name.eq_ignore_ascii_case(&ppk.name)
                        && !c.pk.iter().any(|k| k.eq_ignore_ascii_case(&col.name))
            }) else {
                continue;
            };
            let Some(ch) = c
                .cols
                .iter()
                .find(|col| CHOICE_COLS.contains(&snake(&col.name).as_str()) && is_int(col))
            else {
                continue;
            };
            let Some(ow) = c
                .cols
                .iter()
                .find(|col| OWNERS.contains(&snake(&col.name).as_str()))
            else {
                continue;
            };
            let flag = p
                .cols
                .iter()
                .find(|x| MULTI_FLAGS.contains(&snake(&x.name).as_str()) && is_bool(x));
            let sum = if a.array {
                format!(
                    "(SELECT COALESCE(sum(x), 0) FROM unnest(p.{}) x)",
                    sql.col(a)
                )
            } else {
                format!(
                    "(CASE WHEN json_typeof(CAST(p.{a0} AS json)) = 'array' THEN (SELECT COALESCE(sum(CAST(x AS numeric)), 0) FROM json_array_elements_text(CAST(p.{a0} AS json)) x) ELSE 0 END)",
                    a0 = sql.col(a)
                )
            };
            let (live, notes) = live_rows(sql, c, "v.");
            let mut lw = vec![format!("v.{} = p.{}", sql.col(cr), sql.col(ppk))];
            lw.extend(live);
            let rows = format!(
                "(SELECT count(*) FROM {} v WHERE {})",
                sql.table(c),
                and(&lw)
            );
            let owners = format!(
                "(SELECT count(DISTINCT v.{}) FROM {} v WHERE {})",
                sql.col(ow),
                sql.table(c),
                and(&lw)
            );
            let bound = match flag {
                Some(f) => format!(
                    "CASE WHEN {} THEN {owners} ELSE {rows} END",
                    sql.falsity("p.", f)
                ),
                None => rows.clone(),
            };
            let pn = sql.table(p);
            let query = format!(
                "SELECT p.{pk} AS {pa}, {sum} AS hydo_counted, {bound} AS hydo_bound FROM {pn} p WHERE {sum} > {bound}",
                pk = sql.col(ppk),
                pa = sql.id("parent", false),
            );
            let mutate = if a.array {
                Some(format!(
                    "UPDATE {pn} SET {a0}[1] = {a0}[1] + 1000 WHERE {f}",
                    a0 = sql.col(a),
                    f = sql.first_row(
                        &pn,
                        &sql.col(ppk),
                        &format!(" WHERE cardinality({}) > 0", sql.col(a))
                    )
                ))
            } else {
                None
            };
            let mut n = notes;
            n.insert(
                0,
                format!(
                    "the sum of {} against the rows of {} of the row{}",
                    a.name,
                    c.name,
                    match flag {
                        Some(f) =>
                            format!(", and their owners ({}) where {} is off", ow.name, f.name),
                        None => String::new(),
                    }
                ),
            );
            n.push("counts that come from elsewhere (another server's votes) break it".into());
            let mut evidence = vec![
                format!(
                    "{}: {}.{} keeps counts ({}{})",
                    a.at.show(),
                    p.name,
                    a.name,
                    a.ty,
                    if a.array { " array" } else { "" }
                ),
                format!(
                    "{}: {}.{} and {}.{} say which row and which choice",
                    ch.at.show(),
                    c.name,
                    cr.name,
                    c.name,
                    ch.name
                ),
            ];
            if let Some(f) = flag {
                evidence.push(format!("{}: the flag {}.{}", f.at.show(), p.name, f.name));
            }
            out.push(Promise {
                id: id_of("array_count", p, &a.name),
                rule: "array_count",
                says: format!(
                    "The counts in {}.{} never add up to more than the rows of {} that they count{}.",
                    p.name,
                    a.name,
                    c.name,
                    match flag {
                        Some(f) => format!(", nor, where {} is off, to more than the {} of those rows", f.name, ow.name),
                        None => String::new(),
                    }
                ),
                confidence: "medium",
                evidence,
                body: Body::Sql {
                    query,
                    cases: format!("SELECT count(*) FROM {pn}"),
                    mutate,
                },
                notes: n,
            });
            break;
        }
    }
}

/// Every promise the rules find, in a stable order (by rule, then table and column).
pub fn mine(s: &Schema, sql: &Sql, env: &Env) -> Vec<Promise> {
    PARENTS.with(|m| m.borrow_mut().clear());
    let firsts = common_firsts(s);
    let mut out = Vec::new();
    not_negative(s, sql, env, &firsts, &mut out);
    child_limit(s, sql, env, &firsts, &mut out);
    row_limit(s, sql, env, &mut out);
    no_overlap(s, sql, env, &firsts, &mut out);
    single_choice(s, sql, &firsts, &mut out);
    open_limit(s, sql, env, &firsts, &mut out);
    file_size(s, sql, env, &firsts, &mut out);
    idempotency_lock(s, sql, &mut out);
    group_limit(s, sql, env, &firsts, &mut out);
    pool_limit(s, sql, env, &firsts, &mut out);
    array_count(s, sql, &firsts, &mut out);
    PARENTS.with(|m| m.borrow_mut().clear());
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|p| seen.insert(p.id.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::super::schema::{scan_text, Schema};
    use super::*;

    fn schema(sql: &str) -> Schema {
        let mut s = Schema::default();
        scan_text(&mut s, sql, "db.sql", true);
        s
    }
    fn pg() -> Sql {
        Sql {
            pg: true,
            lite: false,
            prefix: None,
        }
    }

    #[test]
    fn names() {
        assert_eq!(snake("maxViews"), "max_views");
        assert_eq!(snake("noteId"), "note_id");
        assert_eq!(snake("HTTPServer"), "http_server");
        assert_eq!(
            limit_of("max_submissions_count"),
            Some(vec!["submissions".to_string()])
        );
        assert_eq!(
            limit_of("registration_limit"),
            Some(vec!["registration".to_string()])
        );
        assert_eq!(limit_of("max_length"), None);
        assert_eq!(limit_of("max_per_order"), None);
        assert!(has_comparison("if ($this->max <= $this->count)"));
        assert!(!has_comparison("$this->max => $x"));
    }

    #[test]
    fn stock_below_zero_with_its_manage_flag() {
        let s = schema("CREATE TABLE product_inventory (id INT PRIMARY KEY, qty INT NOT NULL DEFAULT 0, manage_stock BOOLEAN NOT NULL); CREATE TABLE order_item (id INT PRIMARY KEY, qty INT); CREATE TABLE stock_movement (id INT PRIMARY KEY, quantity INT); CREATE TABLE p2 (id INT PRIMARY KEY, stock INT UNSIGNED)");
        let env = Env {
            code: vec![(
                "src/cart.js".into(),
                7,
                "if (item.qty > inventory.qty) throw".into(),
            )],
            ..Env::default()
        };
        let ps = mine(&s, &pg(), &env);
        assert_eq!(ps.len(), 1, "{ps:#?}");
        let p = &ps[0];
        assert_eq!(p.rule, "not_negative");
        assert_eq!(p.confidence, "medium");
        let Body::Sql { query, .. } = &p.body else {
            panic!()
        };
        assert_eq!(query, "SELECT \"id\", \"qty\" FROM \"product_inventory\" WHERE \"qty\" < 0 AND \"manage_stock\" IS TRUE");
    }

    #[test]
    fn limit_of_a_parent_counts_its_live_children() {
        let s = schema("CREATE TABLE forms (id INT PRIMARY KEY, max_submissions_count INT); CREATE TABLE form_submissions (id INT PRIMARY KEY, form_id INT, status VARCHAR(20), deleted_at TIMESTAMP); CREATE TABLE form_views (id INT PRIMARY KEY, form_id INT); CREATE TABLE form_templates (id INT PRIMARY KEY, form_id INT)");
        let ps = mine(&s, &pg(), &Env::default());
        let p = ps
            .iter()
            .find(|p| p.rule == "child_limit")
            .expect("child_limit");
        let Body::Sql { query, .. } = &p.body else {
            panic!()
        };
        assert!(query.contains("FROM \"form_submissions\" WHERE (\"status\" IS NULL OR LOWER(CAST(\"status\" AS TEXT)) NOT IN ('draft', 'partial'"), "{query}");
        assert!(
            query.contains(" AND \"deleted_at\" IS NULL) c ON c.hydo_ref = p.\"id\""),
            "{query}"
        );
        assert!(
            query.contains("HAVING count(*) > p.\"max_submissions_count\""),
            "{query}"
        );
        assert_eq!(ps.iter().filter(|p| p.rule == "child_limit").count(), 1);
    }

    #[test]
    fn overlapping_bookings_of_one_room() {
        let s = schema("CREATE TABLE hotel_booking_detail (id INT PRIMARY KEY, id_room INT, id_order INT, date_from DATETIME, date_to DATETIME, is_back_order TINYINT); CREATE TABLE hotel_cart_booking_data (id INT PRIMARY KEY, id_room INT, id_cart INT, date_from DATETIME, date_to DATETIME)");
        let sql = Sql {
            pg: false,
            lite: false,
            prefix: None,
        };
        let ps = mine(&s, &sql, &Env::default());
        let ov: Vec<&Promise> = ps.iter().filter(|p| p.rule == "no_overlap").collect();
        assert_eq!(ov.len(), 1);
        let Body::Sql { query, .. } = &ov[0].body else {
            panic!()
        };
        assert!(
            query.contains("a.`date_from` < b.`date_to` AND b.`date_from` < a.`date_to`"),
            "{query}"
        );
        assert!(
            query.contains("COALESCE(a.`is_back_order`, 0) = 0"),
            "{query}"
        );
    }

    #[test]
    fn single_choice_poll() {
        let s = schema("CREATE TABLE \"poll\" (\"noteId\" varchar(32) NOT NULL, \"multiple\" boolean NOT NULL, CONSTRAINT pk PRIMARY KEY (\"noteId\")); CREATE TABLE \"poll_vote\" (\"id\" varchar(32) NOT NULL PRIMARY KEY, \"userId\" varchar(32) NOT NULL, \"noteId\" varchar(32) NOT NULL, \"choice\" integer NOT NULL); CREATE UNIQUE INDEX \"IDX\" ON \"poll_vote\" (\"userId\", \"noteId\", \"choice\");");
        let ps = mine(&s, &pg(), &Env::default());
        let p = ps
            .iter()
            .find(|p| p.rule == "single_choice")
            .expect("single_choice");
        let Body::Sql { query, .. } = &p.body else {
            panic!()
        };
        assert_eq!(query, "SELECT v.\"userId\", v.\"noteId\", count(*) AS hydo_rows FROM \"poll_vote\" v JOIN \"poll\" p ON p.\"noteId\" = v.\"noteId\" WHERE p.\"multiple\" IS NOT TRUE GROUP BY v.\"userId\", v.\"noteId\" HAVING count(*) > 1");
    }

    #[test]
    fn open_rows_limited_by_a_setting() {
        let s = schema("CREATE TABLE tt2_timesheet (id INT PRIMARY KEY, user INT, start_time DATETIME NOT NULL, end_time DATETIME DEFAULT NULL); CREATE TABLE tt2_configuration (id INT PRIMARY KEY, name VARCHAR(100), value VARCHAR(255)); CREATE TABLE tt2_users (id INT PRIMARY KEY)");
        let settings = open_settings(&[
            (
                "src/Configuration/SystemConfiguration.php".into(),
                "return (int) $this->find('timesheet.active_entries.hard_limit');".into(),
            ),
            (
                "src/DependencyInjection/Configuration.php".into(),
                "->integerNode('hard_limit')\n    ->defaultValue(1)\n".into(),
            ),
            (
                "config/packages/app.yaml".into(),
                "# active_entries:\n#    hard_limit: 3\n".into(),
            ),
        ]);
        assert_eq!(settings.len(), 1, "{settings:?}");
        assert_eq!(settings[0].1, Some(1));
        let env = Env {
            settings,
            ..Env::default()
        };
        let sql = Sql {
            pg: false,
            lite: false,
            prefix: None,
        };
        let ps = mine(&s, &sql, &env);
        let p = ps
            .iter()
            .find(|p| p.rule == "open_limit")
            .expect("open_limit");
        assert_eq!(p.confidence, "high");
        let Body::Sql { query, .. } = &p.body else {
            panic!()
        };
        assert!(query.contains("HAVING count(*) > COALESCE((SELECT CAST(`value` AS SIGNED) FROM `tt2_configuration` WHERE `name` = 'timesheet.active_entries.hard_limit'), 1)"), "{query}");
    }

    #[test]
    fn files_and_idempotency_locks() {
        let s = schema("CREATE TABLE \"File\" (\"id\" text PRIMARY KEY NOT NULL, \"name\" text NOT NULL, \"size\" bigint NOT NULL, \"views\" integer DEFAULT 0 NOT NULL, \"maxViews\" integer); CREATE TABLE api_call (id serial primary key, idempotency_key varchar(190), locked timestamp NULL)");
        let env = Env {
            dirs: vec![(
                "uploader".into(),
                "/data/vol/bind-uploads".into(),
                "/uploader/uploads".into(),
            )],
            store: Some("postgresql".into()),
            ..Env::default()
        };
        let ps = mine(&s, &pg(), &env);
        let rules: Vec<&str> = ps.iter().map(|p| p.rule).collect();
        assert_eq!(
            rules,
            vec!["row_limit", "file_size", "idempotency_lock"],
            "{ps:#?}"
        );
        let Body::Command { run, .. } = &ps[1].body else {
            panic!()
        };
        assert!(run.contains("hydo-sql read sql 'postgresql' 'SELECT CAST(\"size\" AS TEXT) || '\\'' '\\'' || \"name\" AS r FROM \"File\" WHERE \"name\" IS NOT NULL'"), "{run}");
        assert!(run.contains("for d in '/data/vol/bind-uploads'; do"));
    }

    fn my() -> Sql {
        Sql {
            pg: false,
            lite: false,
            prefix: None,
        }
    }

    #[test]
    fn a_quota_through_a_table_of_pairs() {
        let mut s = Schema::default();
        let models = "from django.db import models\n\nclass Order(models.Model):\n    STATUS_PENDING = \"n\"\n    STATUS_PAID = \"p\"\n    STATUS_EXPIRED = \"e\"\n    STATUS_CANCELED = \"c\"\n    STATUS_CHOICE = ((STATUS_PENDING, 'pending'),)\n    code = models.CharField(max_length=16)\n    status = models.CharField(max_length=3, choices=STATUS_CHOICE)\n\nclass Item(models.Model):\n    name = models.CharField(max_length=200)\n\nclass Variation(models.Model):\n    item = models.ForeignKey(Item, on_delete=models.CASCADE)\n\nclass SubEvent(models.Model):\n    name = models.CharField(max_length=200)\n\nclass AbstractPosition(models.Model):\n    item = models.ForeignKey(Item, on_delete=models.PROTECT)\n    variation = models.ForeignKey(Variation, null=True, on_delete=models.PROTECT)\n    subevent = models.ForeignKey(SubEvent, null=True, on_delete=models.PROTECT)\n\n    class Meta:\n        abstract = True\n\nclass OrderPosition(AbstractPosition):\n    order = models.ForeignKey(Order, on_delete=models.PROTECT)\n    canceled = models.BooleanField(default=False)\n\nclass CartPosition(AbstractPosition):\n    cart_id = models.CharField(max_length=255)\n\nclass Quota(models.Model):\n    subevent = models.ForeignKey(SubEvent, null=True, on_delete=models.CASCADE)\n    size = models.PositiveIntegerField(null=True)\n    items = models.ManyToManyField(Item, related_name='quotas')\n    variations = models.ManyToManyField(Variation, related_name='quotas')\n";
        super::super::orm::django(&mut s, models, "app/models.py", "shop");
        assert!(s.table("shop_quota_items").is_some());
        assert!(s
            .table("shop_orderposition")
            .unwrap()
            .col("item_id")
            .is_some());
        assert_eq!(
            s.table("shop_order").unwrap().col("status").unwrap().dead,
            vec!["c".to_string(), "e".to_string()]
        );
        let ps = mine(&s, &pg(), &Env::default());
        let p = ps
            .iter()
            .find(|p| p.rule == "group_limit")
            .expect("group_limit");
        assert_eq!(p.confidence, "medium");
        let Body::Sql { query, mutate, .. } = &p.body else {
            panic!()
        };
        assert!(query.contains("FROM \"shop_quota\" p JOIN \"shop_quota_items\" j ON j.\"quota_id\" = p.\"id\" JOIN \"shop_orderposition\" c ON c.\"item_id\" = j.\"item_id\" JOIN \"shop_order\" o ON o.\"id\" = c.\"order_id\""), "{query}");
        assert!(query.contains("o.\"status\" NOT IN ('c', 'e')"), "{query}");
        assert!(query.contains("c.\"canceled\" IS NOT TRUE"), "{query}");
        assert!(
            query.contains("(p.\"subevent_id\" IS NULL OR p.\"subevent_id\" = c.\"subevent_id\")"),
            "{query}"
        );
        assert!(query.contains("c.\"variation_id\" IN (SELECT \"variation_id\" FROM \"shop_quota_variations\" WHERE \"quota_id\" = p.\"id\")"), "{query}");
        assert!(
            query.contains("p.\"size\" IS NOT NULL")
                && query.ends_with("HAVING count(*) > p.\"size\""),
            "{query}"
        );
        assert!(mutate
            .as_deref()
            .unwrap()
            .starts_with("UPDATE \"shop_quota\" SET \"size\" = 1 WHERE"));
    }

    #[test]
    fn a_night_of_a_room_type_and_a_service_that_takes_several() {
        let s = schema("CREATE TABLE product (id_product int NOT NULL AUTO_INCREMENT, PRIMARY KEY (id_product)); CREATE TABLE htl_room_information (id int NOT NULL AUTO_INCREMENT, id_product int NOT NULL, id_hotel int NOT NULL, PRIMARY KEY (id)); CREATE TABLE htl_booking_detail (id int NOT NULL AUTO_INCREMENT, id_product int NOT NULL, id_order int NOT NULL, id_room int NOT NULL, id_hotel int NOT NULL, date_from datetime NOT NULL, date_to datetime NOT NULL, is_back_order tinyint(4) NOT NULL, PRIMARY KEY (id)); CREATE TABLE htl_hotel_x (id int primary key); CREATE TABLE htl_y (id int primary key)");
        let env = Env {
            code: vec![(
                "classes/Booking.php".into(),
                3,
                "where date_from < $date_to and date_to > $date_from".into(),
            )],
            ..Env::default()
        };
        let ps = mine(&s, &my(), &env);
        let p = ps
            .iter()
            .find(|p| p.rule == "pool_limit")
            .expect("pool_limit");
        assert_eq!(p.confidence, "medium");
        let Body::Sql { query, mutate, .. } = &p.body else {
            panic!()
        };
        assert!(query.contains("JOIN `htl_booking_detail` b ON b.`id_product` = a.`id_product` AND b.`date_from` <= a.`date_from` AND a.`date_from` < b.`date_to`"), "{query}");
        assert!(query.contains("HAVING count(*) > (SELECT count(*) FROM `htl_room_information` r WHERE r.`id_product` = a.`id_product`)"), "{query}");
        assert!(
            query.contains("COALESCE(a.`is_back_order`, 0) = 0"),
            "{query}"
        );
        assert!(mutate.is_some());
        let o = ps
            .iter()
            .find(|p| p.rule == "no_overlap")
            .expect("no_overlap");
        let Body::Sql { mutate, .. } = &o.body else {
            panic!()
        };
        assert!(
            mutate.as_deref().unwrap().starts_with(
                "INSERT INTO `htl_booking_detail` (`id_product`, `id_order`, `id_room`"
            ),
            "{mutate:?}"
        );
        // a provider's appointments, of a service that may take several attendants at once
        let s = schema("CREATE TABLE services (id bigint NOT NULL AUTO_INCREMENT, attendants_number int DEFAULT 1, PRIMARY KEY (id)); CREATE TABLE appointments (id bigint NOT NULL AUTO_INCREMENT, start_datetime datetime, end_datetime datetime, is_unavailability tinyint DEFAULT 0, id_users_provider bigint, id_users_customer bigint, id_services bigint, PRIMARY KEY (id))");
        let ps = mine(&s, &my(), &Env::default());
        let o = ps
            .iter()
            .find(|p| p.rule == "no_overlap")
            .expect("no_overlap");
        let Body::Sql { query, .. } = &o.body else {
            panic!()
        };
        assert!(
            query.contains("LEFT JOIN `services` hydo_c ON hydo_c.`id` = a.`id_services`"),
            "{query}"
        );
        assert!(
            query.contains("COALESCE(hydo_c.`attendants_number`, 1) <= 1"),
            "{query}"
        );
        assert!(
            query.contains("COALESCE(a.`is_unavailability`, 0) = 0")
                && query.contains("COALESCE(b.`is_unavailability`, 0) = 0"),
            "{query}"
        );
    }

    #[test]
    fn counts_in_an_array() {
        let s = schema("CREATE TABLE \"poll\" (\"noteId\" character varying(32) NOT NULL, \"multiple\" boolean NOT NULL, \"choices\" character varying(128) array NOT NULL DEFAULT '{}'::varchar[], \"votes\" integer array NOT NULL, CONSTRAINT \"PK_1\" PRIMARY KEY (\"noteId\")); CREATE TABLE \"poll_vote\" (\"id\" character varying(32) NOT NULL, \"userId\" character varying(32) NOT NULL, \"noteId\" character varying(32) NOT NULL, \"choice\" integer NOT NULL, CONSTRAINT \"PK_2\" PRIMARY KEY (\"id\")); CREATE UNIQUE INDEX \"IDX_1\" ON \"poll_vote\" (\"userId\", \"noteId\", \"choice\")");
        assert!(s.table("poll").unwrap().col("votes").unwrap().array);
        assert_eq!(s.table("poll").unwrap().col("votes").unwrap().ty, "integer");
        let ps = mine(&s, &pg(), &Env::default());
        let p = ps
            .iter()
            .find(|p| p.rule == "array_count")
            .expect("array_count");
        let Body::Sql { query, mutate, .. } = &p.body else {
            panic!()
        };
        assert!(
            query.contains("(SELECT COALESCE(sum(x), 0) FROM unnest(p.\"votes\") x)"),
            "{query}"
        );
        assert!(query.contains("CASE WHEN p.\"multiple\" IS NOT TRUE THEN (SELECT count(DISTINCT v.\"userId\") FROM \"poll_vote\" v WHERE v.\"noteId\" = p.\"noteId\")"), "{query}");
        assert!(mutate
            .as_deref()
            .unwrap()
            .starts_with("UPDATE \"poll\" SET \"votes\"[1] = \"votes\"[1] + 1000 WHERE"));
        // the single-choice rule's planted change: a second vote of one user with another choice
        let sc = ps
            .iter()
            .find(|p| p.rule == "single_choice")
            .expect("single_choice");
        let Body::Sql { mutate, .. } = &sc.body else {
            panic!()
        };
        let m = mutate.as_deref().unwrap();
        assert!(m.starts_with("INSERT INTO \"poll_vote\" (\"id\", \"userId\", \"noteId\", \"choice\") SELECT CAST(\"id\" AS TEXT) || 'h' || 1, \"userId\", \"noteId\", \"choice\" + 1 FROM \"poll_vote\" WHERE \"id\" IN (SELECT hydo_pk FROM (SELECT min(\"id\") AS hydo_pk FROM \"poll_vote\" WHERE \"noteId\" IN (SELECT \"noteId\" FROM \"poll\" WHERE \"multiple\" IS NOT TRUE)) hydo_x)"), "{m}");
    }
}
