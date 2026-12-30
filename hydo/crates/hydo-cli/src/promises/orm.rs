//! The ORM front ends of promise mining: Laravel migrations (`Schema::create`/`Schema::table`
//! with a `Blueprint`), Django models (`models.Model`), and SQLAlchemy declarative models
//! (`__tablename__` with `Column`/`mapped_column`). Each fills the schema model of `schema.rs`.
//! They read text, without running the code.

use super::schema::{key_of, Col, Fk, Loc, Schema, Table, Uniq};

/// The text inside the parentheses that start at `open` (`s[open] == '('`), skipping strings;
/// and the index after the closing one.
pub fn balanced(s: &str, open: usize, o: u8, c: u8) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = open;
    let mut q: Option<u8> = None;
    while i < b.len() {
        let ch = b[i];
        if ch == b'\\' {
            i += 2;
            continue;
        }
        match q {
            Some(x) if ch == x => q = None,
            Some(_) => {}
            None if ch == b'\'' || ch == b'"' => q = Some(ch),
            None if ch == o => depth += 1,
            None if ch == c => {
                depth -= 1;
                if depth == 0 {
                    return Some((s[open + 1..i].to_string(), i + 1));
                }
            }
            None => {}
        }
        i += 1;
    }
    None
}

/// The first string literal of `s` ('...' or "...").
pub fn first_str(s: &str) -> Option<String> {
    let i = s.find(['\'', '"'])?;
    let q = s.as_bytes()[i];
    let rest = &s[i + 1..];
    let j = rest.find(q as char)?;
    Some(rest[..j].to_string())
}

/// Every string literal of `s`.
pub fn strs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find(['\'', '"']) {
        let q = rest.as_bytes()[i] as char;
        let r = &rest[i + 1..];
        let Some(j) = r.find(q) else { break };
        out.push(r[..j].to_string());
        rest = &r[j + 1..];
    }
    out
}

pub fn line_at(text: &str, pos: usize) -> usize {
    text[..pos.min(text.len())].matches('\n').count() + 1
}

// ---------------------------------------------------------------- Laravel

const LARAVEL_TYPES: &[(&str, &str)] = &[
    ("bigIncrements", "bigint"),
    ("increments", "int"),
    ("id", "bigint"),
    ("integer", "int"),
    ("bigInteger", "bigint"),
    ("smallInteger", "smallint"),
    ("tinyInteger", "tinyint"),
    ("mediumInteger", "int"),
    ("unsignedInteger", "int"),
    ("unsignedBigInteger", "bigint"),
    ("unsignedSmallInteger", "smallint"),
    ("unsignedTinyInteger", "tinyint"),
    ("decimal", "decimal"),
    ("unsignedDecimal", "decimal"),
    ("float", "float"),
    ("double", "double"),
    ("boolean", "boolean"),
    ("string", "varchar"),
    ("char", "char"),
    ("text", "text"),
    ("mediumText", "text"),
    ("longText", "text"),
    ("json", "json"),
    ("jsonb", "jsonb"),
    ("uuid", "uuid"),
    ("ulid", "char"),
    ("date", "date"),
    ("dateTime", "datetime"),
    ("dateTimeTz", "timestamptz"),
    ("timestamp", "timestamp"),
    ("timestampTz", "timestamptz"),
    ("time", "time"),
    ("enum", "enum"),
    ("foreignId", "bigint"),
    ("foreignUuid", "uuid"),
    ("foreignUlid", "char"),
    ("binary", "blob"),
];

/// The table that a Laravel model class names by convention: `Form` -> `forms`.
fn laravel_table_of_class(class: &str) -> String {
    let last = class
        .rsplit(['\\', ':'])
        .find(|x| !x.is_empty() && *x != "class")
        .unwrap_or(class);
    plural(&super::mine::snake(last))
}

pub fn plural(w: &str) -> String {
    if w.ends_with('y') && !w.ends_with("ay") && !w.ends_with("ey") && !w.ends_with("oy") {
        format!("{}ies", &w[..w.len() - 1])
    } else if w.ends_with('s') || w.ends_with('x') || w.ends_with("ch") || w.ends_with("sh") {
        format!("{w}es")
    } else {
        format!("{w}s")
    }
}

/// The `up()` part of a migration file: the text without its `down()` method.
pub fn up_part(text: &str) -> String {
    let l = text.to_lowercase();
    let downs = [
        "function down(",
        "async down(",
        "def downgrade(",
        "def down(",
        "exports.down",
        "down: async",
        "down = async",
        "public void down(",
        "func down(",
    ];
    let ups = [
        "function up(",
        "async up(",
        "def upgrade(",
        "def up(",
        "exports.up",
        "up: async",
        "up = async",
        "public void up(",
        "func up(",
    ];
    let d = downs.iter().filter_map(|w| l.find(w)).min();
    let u = ups.iter().filter_map(|w| l.find(w)).min();
    match (d, u) {
        (Some(d), Some(u)) if d > u => text[..d].to_string(),
        (Some(d), Some(u)) => format!("{}{}", &text[..d], &text[u..]),
        (Some(d), None) => text[..d].to_string(),
        _ => text.to_string(),
    }
}

/// A Laravel migration: every `Schema::create('t', ...)` and `Schema::table('t', ...)` of its
/// `up()`.
pub fn laravel(s: &mut Schema, text: &str, file: &str) -> usize {
    let text = up_part(text);
    let mut n = 0;
    let mut at = 0;
    while let Some(k) = text[at..].find("Schema::").map(|x| x + at) {
        at = k + 8;
        let rest = &text[at..];
        let create = rest.starts_with("create(");
        // `Schema::rename('old', 'new')`, `Schema::drop('t')`, `Schema::dropIfExists('t')`
        let rename = rest.starts_with("rename(");
        let drop = rest.starts_with("drop(") || rest.starts_with("dropIfExists(");
        if rename || drop {
            let open = at + rest.find('(').unwrap_or(0);
            if let Some((args, end)) = balanced(&text, open, b'(', b')') {
                at = end;
                let names = strs(&args);
                match (rename, names.as_slice()) {
                    (true, [old, new, ..]) => {
                        if let Some(t) = s.table_mut(old) {
                            t.name = new.clone();
                        }
                    }
                    (false, [t, ..]) => s.drop_table(t),
                    _ => {}
                }
                n += 1;
            }
            continue;
        }
        if !create && !rest.starts_with("table(") {
            continue;
        }
        let open = at + rest.find('(').unwrap_or(0);
        let Some((args, end)) = balanced(&text, open, b'(', b')') else {
            continue;
        };
        at = end;
        let Some(name) = first_str(&args) else {
            continue;
        };
        let line = line_at(&text, k);
        let loc = Loc {
            file: file.to_string(),
            line,
        };
        let body_start = args.find('{').map(|i| open + 1 + i);
        let Some(bs) = body_start else { continue };
        let Some((body, _)) = balanced(&text, bs, b'{', b'}') else {
            continue;
        };
        let mut t = if create {
            Table {
                name: name.clone(),
                at: loc.clone(),
                source: "laravel",
                ..Table::default()
            }
        } else {
            match s.table(&name) {
                Some(t) => t.clone(),
                None => Table {
                    name: name.clone(),
                    at: loc.clone(),
                    source: "laravel",
                    ..Table::default()
                },
            }
        };
        blueprint(&mut t, &body, &text, bs, file);
        if create {
            s.put(t);
        } else if let Some(old) = s.table_mut(&name) {
            *old = t;
        } else {
            s.put(t);
        }
        n += 1;
    }
    n
}

fn blueprint(t: &mut Table, body: &str, text: &str, body_at: usize, file: &str) {
    for (off, stmt) in body.split(';').scan(0usize, |p, x| {
        let o = *p;
        *p += x.len() + 1;
        Some((o, x))
    }) {
        let st = stmt.trim();
        let Some(r) = st.find("$table->") else {
            continue;
        };
        let call = &st[r + 8..];
        let Some(p) = call.find('(') else { continue };
        let method = &call[..p];
        let Some((args, after)) = balanced(call, p, b'(', b')') else {
            continue;
        };
        let chain = &call[after..];
        let line = line_at(
            text,
            body_at + 1 + off + stmt.len() - stmt.trim_start().len(),
        );
        let loc = Loc {
            file: file.to_string(),
            line,
        };
        let names = strs(&args);
        match method {
            "timestamps" | "timestampsTz" | "nullableTimestamps" => {
                for n in ["created_at", "updated_at"] {
                    t.put_col(Col {
                        name: n.into(),
                        ty: "timestamp".into(),
                        nullable: true,
                        at: loc.clone(),
                        ..Col::default()
                    });
                }
                continue;
            }
            "softDeletes" | "softDeletesTz" => {
                t.put_col(Col {
                    name: names
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "deleted_at".into()),
                    ty: "timestamp".into(),
                    nullable: true,
                    at: loc,
                    ..Col::default()
                });
                continue;
            }
            "dropColumn" | "dropColumns" => {
                for n in names {
                    t.cols.retain(|c| c.name != n);
                }
                continue;
            }
            "renameColumn" if names.len() == 2 => {
                if let Some(c) = t.cols.iter_mut().find(|c| c.name == names[0]) {
                    c.name = names[1].clone();
                }
                continue;
            }
            "unique" => {
                let cols = if args.trim_start().starts_with('[') {
                    let inner = args.split(']').next().unwrap_or("");
                    strs(inner)
                } else {
                    names.into_iter().take(1).collect()
                };
                if !cols.is_empty() {
                    t.uniques.push(Uniq {
                        name: None,
                        cols,
                        pred: None,
                        at: loc,
                    });
                }
                continue;
            }
            "primary" => {
                t.pk = if args.trim_start().starts_with('[') {
                    strs(args.split(']').next().unwrap_or(""))
                } else {
                    names.into_iter().take(1).collect()
                };
                continue;
            }
            "foreign" => {
                if let (Some(c), Some(on)) = (names.first(), chain.find("->on(")) {
                    let tn = first_str(&chain[on..]).unwrap_or_default();
                    let refs = chain
                        .find("->references(")
                        .and_then(|r| first_str(&chain[r..]))
                        .into_iter()
                        .collect();
                    t.fks.push(Fk {
                        cols: vec![c.clone()],
                        table: tn.to_lowercase(),
                        refs,
                    });
                }
                continue;
            }
            "morphs" | "nullableMorphs" | "uuidMorphs" => {
                if let Some(b) = names.first() {
                    for (n, ty) in [
                        (format!("{b}_type"), "varchar"),
                        (format!("{b}_id"), "bigint"),
                    ] {
                        t.put_col(Col {
                            name: n,
                            ty: ty.into(),
                            nullable: method.starts_with("nullable"),
                            at: loc.clone(),
                            ..Col::default()
                        });
                    }
                }
                continue;
            }
            _ => {}
        }
        let Some((_, ty)) = LARAVEL_TYPES.iter().find(|(m, _)| *m == method) else {
            continue;
        };
        let name = if method == "foreignIdFor" {
            continue;
        } else if method == "id" || method == "increments" || method == "bigIncrements" {
            names.first().cloned().unwrap_or_else(|| "id".into())
        } else {
            match names.first() {
                Some(n) => n.clone(),
                None => continue,
            }
        };
        let mut c = Col {
            name: name.clone(),
            ty: ty.to_string(),
            nullable: chain.contains("->nullable(") && !chain.contains("->nullable(false)"),
            has_default: chain.contains("->default(") || chain.contains("->useCurrent("),
            unsigned: method.starts_with("unsigned") || chain.contains("->unsigned("),
            at: loc.clone(),
            ..Col::default()
        };
        if matches!(method, "id" | "increments" | "bigIncrements") {
            t.pk = vec![name.clone()];
            c.has_default = true;
            c.unsigned = true;
        }
        if chain.contains("->primary(") {
            t.pk = vec![name.clone()];
        }
        if chain.contains("->unique(") {
            t.uniques.push(Uniq {
                name: None,
                cols: vec![name.clone()],
                pred: None,
                at: loc.clone(),
            });
        }
        if method == "foreignId" || method == "foreignUuid" || method == "foreignUlid" {
            let target = chain
                .find("->constrained(")
                .map(|i| {
                    first_str(&chain[i..chain[i..].find(')').map(|e| e + i).unwrap_or(chain.len())])
                })
                .map(|x| x.unwrap_or_else(|| plural(name.trim_end_matches("_id"))));
            if let Some(tn) = target {
                t.fks.push(Fk {
                    cols: vec![name.clone()],
                    table: tn.to_lowercase(),
                    refs: Vec::new(),
                });
            }
        }
        t.put_col(c);
    }
    // `$table->foreignIdFor(Model::class, 'col')`: the column, and the model's table by
    // convention
    let mut rest = body;
    while let Some(i) = rest.find("$table->foreignIdFor(") {
        let r = &rest[i + "$table->foreignIdFor(".len() - 1..];
        let Some((args, _)) = balanced(r, 0, b'(', b')') else {
            break;
        };
        let class = args
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches("::class")
            .to_string();
        let col = strs(&args).first().cloned().unwrap_or_else(|| {
            format!(
                "{}_id",
                super::mine::snake(class.rsplit('\\').next().unwrap_or(&class))
            )
        });
        let line = line_at(text, body_at + 1 + (body.len() - rest.len()) + i);
        t.put_col(Col {
            name: col.clone(),
            ty: "bigint".into(),
            nullable: r.contains("->nullable("),
            unsigned: true,
            at: Loc {
                file: file.to_string(),
                line,
            },
            ..Col::default()
        });
        t.fks.push(Fk {
            cols: vec![col],
            table: laravel_table_of_class(&class),
            refs: Vec::new(),
        });
        rest = &rest[i + 10..];
    }
}

// ---------------------------------------------------------------- Python class bodies

/// The classes of a Python file: (name, bases, body, the line of `class`).
fn py_classes(text: &str) -> Vec<(String, String, String, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim_start();
        let ind = l.len() - t.len();
        if let Some(rest) = t.strip_prefix("class ") {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let bases = rest
                .find('(')
                .and_then(|o| rest[o..].find(')').map(|e| rest[o + 1..o + e].to_string()))
                .unwrap_or_default();
            let mut body = String::new();
            let mut j = i + 1;
            while j < lines.len() {
                let lj = lines[j];
                let tj = lj.trim_start();
                if !tj.is_empty()
                    && lj.len() - tj.len() <= ind
                    && !tj.starts_with('#')
                    && !tj.starts_with(')')
                {
                    break;
                }
                body.push_str(lj);
                body.push('\n');
                j += 1;
            }
            out.push((name, bases, body, i + 1));
            i += 1;
            continue;
        }
        i += 1;
    }
    out
}

/// `name = call(...)` assignments at the first indentation of a class body: (name, the call's
/// function, its arguments, the line offset in the body).
fn py_fields(body: &str) -> Vec<(String, String, String, usize)> {
    let mut out = Vec::new();
    let first = body
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .unwrap_or(4);
    let mut pos = 0;
    for (n, l) in body.lines().enumerate() {
        let start = pos;
        pos += l.len() + 1;
        let t = l.trim_start();
        if l.len() - t.len() != first {
            continue;
        }
        let Some(eq) = t.find('=') else { continue };
        let name = t[..eq].trim();
        let name = name.split(':').next().unwrap_or(name).trim();
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let rhs = t[eq + 1..].trim_start();
        if rhs.starts_with('=') {
            continue;
        }
        let Some(p) = rhs.find('(') else { continue };
        let func = rhs[..p].trim().to_string();
        let abs = start + (l.len() - t.len()) + eq + 1 + (t[eq + 1..].len() - rhs.len()) + p;
        let Some((args, _)) = balanced(body, abs, b'(', b')') else {
            continue;
        };
        out.push((name.to_string(), func, args, n));
    }
    out
}

/// A keyword argument's text: `nullable=True` -> `True`.
pub fn kwarg(args: &str, k: &str) -> Option<String> {
    let mut depth = 0;
    let b = args.as_bytes();
    let pat = format!("{k}=");
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0
            && args[i..].starts_with(&pat)
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
        {
            let v = &args[i + pat.len()..];
            let mut d = 0;
            let end = v
                .char_indices()
                .find(|(_, c)| {
                    match c {
                        '(' | '[' | '{' => d += 1,
                        ')' | ']' | '}' => d -= 1,
                        _ => {}
                    }
                    d < 0 || (d == 0 && *c == ',')
                })
                .map(|x| x.0)
                .unwrap_or(v.len());
            return Some(v[..end].trim().to_string());
        }
        i += 1;
    }
    None
}

fn py_type(ty: &str) -> String {
    let t = ty.rsplit('.').next().unwrap_or(ty).to_lowercase();
    let t = t.trim_end_matches("field").to_string();
    match t.as_str() {
        "positiveinteger"
        | "positivesmallinteger"
        | "positivebiginteger"
        | "integer"
        | "smallinteger"
        | "biginteger"
        | "int"
        | "autofield"
        | "bigauto"
        | "smallauto" => "int".into(),
        "decimal" | "numeric" | "float" => "decimal".into(),
        "boolean" | "nullboolean" | "bool" => "boolean".into(),
        "char" | "string" | "slug" | "email" | "url" | "unicode" | "text" | "unicodetext" => {
            "varchar".into()
        }
        "datetime" | "date" | "time" | "utcdatetime" => "timestamp".into(),
        "foreignkey" | "onetoone" => "fk".into(),
        x => x.into(),
    }
}

// ---------------------------------------------------------------- Django

/// Django models of one `models.py` (or a file of a `models/` package): `app_label` is the
/// app's label (its `AppConfig.label`, else its package's name).
/// The words of a value's name that say that a row no longer counts (`STATUS_CANCELED`).
pub const DEAD_WORDS: &[&str] = &[
    "abandoned",
    "draft",
    "partial",
    "cancelled",
    "canceled",
    "rejected",
    "withdrawn",
    "refunded",
    "deleted",
    "expired",
    "failed",
    "void",
    "voided",
];

/// `NAME = "lit"` assignments at the first indentation of a class body (Python constants, the
/// members of a `TextChoices` class): (name, literal).
fn py_consts(body: &str) -> Vec<(String, String)> {
    let first = body
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .unwrap_or(4);
    let mut out = Vec::new();
    for l in body.lines() {
        let t = l.trim_start();
        if l.len() - t.len() != first {
            continue;
        }
        let Some(eq) = t.find('=') else { continue };
        let name = t[..eq].trim();
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            continue;
        }
        let rhs = t[eq + 1..].trim_start();
        if rhs.starts_with('\'') || rhs.starts_with('"') {
            if let Some(v) = first_str(rhs) {
                out.push((name.to_string(), v));
            }
        }
    }
    out
}

/// The stored values of `col` whose constant names say that the row no longer counts: the
/// constants `COL_<WORD>` of the class, or the members of the choices class that `choices=`
/// names.
fn dead_values(
    col: &str,
    args: &str,
    consts: &[(String, String)],
    choice_classes: &std::collections::BTreeMap<String, Vec<(String, String)>>,
) -> Vec<String> {
    let Some(ch) = kwarg(args, "choices") else {
        return Vec::new();
    };
    let dead = |n: &str| n.to_lowercase().split('_').any(|w| DEAD_WORDS.contains(&w));
    let mut out: Vec<String> = Vec::new();
    let class = ch.split('.').next().unwrap_or("").trim();
    if let Some(members) = choice_classes.get(class) {
        out.extend(
            members
                .iter()
                .filter(|(n, _)| dead(n))
                .map(|(_, v)| v.clone()),
        );
    }
    let pre = format!("{}_", col.to_uppercase());
    out.extend(
        consts
            .iter()
            .filter(|(n, _)| n.starts_with(&pre) && dead(&n[pre.len()..]))
            .map(|(_, v)| v.clone()),
    );
    out.sort();
    out.dedup();
    out
}

/// The fields of the abstract classes that `bases` names, theirs first (a few levels):
/// (name, function, arguments, file, line).
fn inherited_fields(
    s: &Schema,
    bases: &str,
    depth: usize,
) -> Vec<(String, String, String, String, usize)> {
    let mut out = Vec::new();
    if depth > 4 {
        return out;
    }
    for b in bases.split(',') {
        let b = b.trim().rsplit('.').next().unwrap_or("").trim();
        if let Some((file, line, body, up)) = s.bases.get(b) {
            out.extend(inherited_fields(s, up, depth + 1));
            for (n, f, a, off) in py_fields(body) {
                out.retain(|x: &(String, String, String, String, usize)| x.0 != n);
                out.push((n, f, a, file.clone(), line + 1 + off));
            }
        }
    }
    out
}

pub fn django(s: &mut Schema, text: &str, file: &str, app_label: &str) -> usize {
    let mut n = 0;
    let classes = py_classes(text);
    // the abstract models first: their subclasses in this file and later files inherit them
    let mut choice_classes: std::collections::BTreeMap<String, Vec<(String, String)>> =
        Default::default();
    for (class, bases, body, line) in &classes {
        if bases.contains("Choices") {
            choice_classes.insert(class.clone(), py_consts(body));
        }
        let meta = body.find("class Meta").map(|i| &body[i..]).unwrap_or("");
        if meta.contains("abstract = True") {
            s.bases.insert(
                class.clone(),
                (file.to_string(), *line, body.clone(), bases.clone()),
            );
        }
    }
    for (class, bases, body, line) in classes {
        if bases.is_empty() || class == "Meta" {
            continue;
        }
        // the fields of the abstract classes it extends, then its own
        let mut all: Vec<(String, String, String, String, usize)> = inherited_fields(s, &bases, 0);
        let own = py_fields(&body);
        let is_model = own
            .iter()
            .any(|(_, f, _, _)| f.starts_with("models.") && f.ends_with("Field"))
            || bases.contains("Model")
            || !all.is_empty();
        if !is_model {
            continue;
        }
        let meta = body.find("class Meta").map(|i| &body[i..]).unwrap_or("");
        if meta.contains("abstract = True") || meta.contains("proxy = True") {
            continue;
        }
        let consts = py_consts(&body);
        for (f, fu, a, off) in own {
            all.retain(|x| x.0 != f);
            all.push((f, fu, a, file.to_string(), line + 1 + off));
        }
        let fields = all;
        let name = meta
            .find("db_table")
            .and_then(|i| first_str(&meta[i..]))
            .unwrap_or_else(|| format!("{}_{}", app_label, class.to_lowercase()));
        let mut t = Table {
            name: name.clone(),
            at: Loc {
                file: file.to_string(),
                line,
            },
            source: "django",
            pk: vec!["id".into()],
            ..Table::default()
        };
        t.put_col(Col {
            name: "id".into(),
            ty: "int".into(),
            at: t.at.clone(),
            has_default: true,
            ..Col::default()
        });
        let mut joins: Vec<Table> = Vec::new();
        for (fname, func, args, ffile, fline) in fields {
            if !func.contains("Field")
                && !func.ends_with("ForeignKey")
                && !func.ends_with("OneToOneField")
            {
                continue;
            }
            let loc = Loc {
                file: ffile.clone(),
                line: fline,
            };
            if func.ends_with("ManyToManyField") {
                // Django makes the table of the pairs itself, unless `through=` names a model
                if kwarg(&args, "through").is_none() {
                    if let Some(j) = django_m2m(&name, &class, &fname, &args, app_label, &loc) {
                        joins.push(j);
                    }
                }
                continue;
            }
            let ty = py_type(&func);
            let fk = ty == "fk";
            let col = kwarg(&args, "db_column")
                .and_then(|v| first_str(&v))
                .unwrap_or_else(|| {
                    if fk {
                        format!("{fname}_id")
                    } else {
                        fname.clone()
                    }
                });
            let nullable = kwarg(&args, "null").is_some_and(|v| v == "True");
            let c = Col {
                name: col.clone(),
                ty: if fk { "int".into() } else { ty },
                nullable,
                has_default: kwarg(&args, "default").is_some(),
                unsigned: func.contains("Positive"),
                at: loc.clone(),
                dead: dead_values(&fname, &args, &consts, &choice_classes),
                ..Col::default()
            };
            if fk {
                let target = args.split(',').next().unwrap_or("").trim();
                let target = first_str(target).unwrap_or_else(|| target.to_string());
                let target = target.rsplit('.').next().unwrap_or(&target).to_string();
                let tn = if target == "self" {
                    name.clone()
                } else if target.contains('_') || target.chars().all(|c| !c.is_uppercase()) {
                    target.to_lowercase()
                } else {
                    format!("{}_{}", app_label, target.to_lowercase())
                };
                t.fks.push(Fk {
                    cols: vec![col.clone()],
                    table: tn,
                    refs: Vec::new(),
                });
                if func.ends_with("OneToOneField") {
                    t.uniques.push(Uniq {
                        name: None,
                        cols: vec![col.clone()],
                        pred: None,
                        at: loc.clone(),
                    });
                }
            }
            if kwarg(&args, "unique").is_some_and(|v| v == "True") {
                t.uniques.push(Uniq {
                    name: None,
                    cols: vec![col.clone()],
                    pred: None,
                    at: loc.clone(),
                });
            }
            if kwarg(&args, "primary_key").is_some_and(|v| v == "True") {
                t.cols.retain(|x| x.name != "id");
                t.pk = vec![col.clone()];
            }
            t.put_col(c);
        }
        // Meta: unique_together and UniqueConstraint(fields=[...], condition=...)
        if let Some(i) = meta.find("unique_together") {
            let v = &meta[i..];
            if let Some(o) = v.find(['(', '[']) {
                let close = if v.as_bytes()[o] == b'(' { b')' } else { b']' };
                if let Some((inner, _)) = balanced(v, o, v.as_bytes()[o], close) {
                    let groups: Vec<&str> = inner.split(['(', '[']).collect();
                    let mut any = false;
                    for g in &groups {
                        let cols = strs(g.split([')', ']']).next().unwrap_or(""));
                        if cols.len() > 1 || (cols.len() == 1 && groups.len() == 1) {
                            t.uniques.push(Uniq {
                                name: None,
                                cols: cols.iter().map(|c| fk_col(&t, c)).collect(),
                                pred: None,
                                at: t.at.clone(),
                            });
                            any = true;
                        }
                    }
                    if !any {
                        let cols = strs(&inner);
                        if !cols.is_empty() {
                            t.uniques.push(Uniq {
                                name: None,
                                cols: cols.iter().map(|c| fk_col(&t, c)).collect(),
                                pred: None,
                                at: t.at.clone(),
                            });
                        }
                    }
                }
            }
        }
        let mut rest = meta;
        while let Some(i) = rest.find("UniqueConstraint(") {
            let o = i + "UniqueConstraint".len();
            if let Some((args, end)) = balanced(rest, o, b'(', b')') {
                if let Some(f) = kwarg(&args, "fields") {
                    let cols: Vec<String> = strs(&f).iter().map(|c| fk_col(&t, c)).collect();
                    if !cols.is_empty() {
                        t.uniques.push(Uniq {
                            name: None,
                            cols,
                            // a Q() condition is Python, not SQL: it marks the key as partial
                            pred: kwarg(&args, "condition").map(|_| "partial".to_string()),
                            at: t.at.clone(),
                        });
                    }
                }
                rest = &rest[end..];
            } else {
                break;
            }
        }
        s.put(t);
        for j in joins {
            s.put(j);
        }
        n += 1;
    }
    n
}

/// The table that Django makes for a `ManyToManyField` without `through=`: `<table>_<field>`
/// (or `db_table=`), with `<model>_id` and `<target>_id`, unique together.
fn django_m2m(
    table: &str,
    class: &str,
    field: &str,
    args: &str,
    app_label: &str,
    at: &Loc,
) -> Option<Table> {
    let target = args.split(',').next().unwrap_or("").trim();
    let target = first_str(target).unwrap_or_else(|| target.to_string());
    let target = target.rsplit('.').next().unwrap_or(&target).to_string();
    if target.is_empty() || target.contains('=') {
        return None;
    }
    let me = class.to_lowercase();
    let (tt, other) = if target == "self" || target.eq_ignore_ascii_case(class) {
        (table.to_string(), me.clone())
    } else {
        (
            format!("{}_{}", app_label, target.to_lowercase()),
            target.to_lowercase(),
        )
    };
    let (a, b) = if other == me {
        (format!("from_{me}_id"), format!("to_{me}_id"))
    } else {
        (format!("{me}_id"), format!("{other}_id"))
    };
    let name = kwarg(args, "db_table")
        .and_then(|v| first_str(&v))
        .unwrap_or_else(|| format!("{table}_{field}"));
    let mut j = Table {
        name,
        at: at.clone(),
        source: "django",
        pk: vec!["id".into()],
        ..Table::default()
    };
    for (c, ty) in [("id", "int"), (a.as_str(), "int"), (b.as_str(), "int")] {
        j.put_col(Col {
            name: c.into(),
            ty: ty.into(),
            has_default: c == "id",
            at: at.clone(),
            ..Col::default()
        });
    }
    j.fks.push(Fk {
        cols: vec![a.clone()],
        table: table.to_lowercase(),
        refs: Vec::new(),
    });
    j.fks.push(Fk {
        cols: vec![b.clone()],
        table: tt.to_lowercase(),
        refs: Vec::new(),
    });
    j.uniques.push(Uniq {
        name: None,
        cols: vec![a, b],
        pred: None,
        at: at.clone(),
    });
    Some(j)
}

/// A field name of `unique_together` as its column (a foreign key's `<name>_id`).
fn fk_col(t: &Table, f: &str) -> String {
    let id = format!("{f}_id");
    if t.col(&id).is_some() {
        id
    } else {
        f.to_string()
    }
}

// ---------------------------------------------------------------- SQLAlchemy

/// SQLAlchemy declarative models of one Python file.
pub fn sqlalchemy(s: &mut Schema, text: &str, file: &str) -> usize {
    let mut n = 0;
    for (_, _, body, line) in py_classes(text) {
        let Some(tn_at) = body.find("__tablename__") else {
            continue;
        };
        let Some(name) = first_str(
            &body[tn_at
                ..body[tn_at..]
                    .find('\n')
                    .map(|e| e + tn_at)
                    .unwrap_or(body.len())],
        ) else {
            continue;
        };
        let args_text = body
            .find("__table_args__")
            .map(|i| {
                let v = &body[i..];
                match v.find(['(', '{']) {
                    Some(o) => {
                        let (op, cl) = if v.as_bytes()[o] == b'(' {
                            (b'(', b')')
                        } else {
                            (b'{', b'}')
                        };
                        balanced(v, o, op, cl).map(|x| x.0).unwrap_or_default()
                    }
                    None => String::new(),
                }
            })
            .unwrap_or_default();
        let schema = args_text
            .find("'schema'")
            .or_else(|| args_text.find("\"schema\""))
            .and_then(|i| first_str(&args_text[i + 8..]));
        let mut t = Table {
            name: name.clone(),
            schema: schema.clone(),
            at: Loc {
                file: file.to_string(),
                line,
            },
            source: "sqlalchemy",
            ..Table::default()
        };
        for (fname, func, args, off) in py_fields(&body) {
            let f = func.rsplit('.').next().unwrap_or(&func);
            if f != "Column" && f != "mapped_column" {
                continue;
            }
            let loc = Loc {
                file: file.to_string(),
                line: line + 1 + off,
            };
            let parts = split_top(&args);
            let mut col = fname.clone();
            let mut ty = String::new();
            for p in &parts {
                let p = p.trim();
                if p.contains('=') && !p.contains('(')
                    || p.split('(').next().unwrap_or("").contains('=')
                {
                    continue;
                }
                if (p.starts_with('\'') || p.starts_with('"')) && ty.is_empty() && col == fname {
                    if let Some(sv) = first_str(p) {
                        col = sv;
                    }
                    continue;
                }
                if p.contains("ForeignKey(") {
                    if let Some(target) = first_str(p) {
                        let segs: Vec<&str> = target.split('.').collect();
                        let tk = match segs.len() {
                            3 => key_of(Some(segs[0]), segs[1]),
                            2 => key_of(None, segs[0]),
                            _ => target.to_lowercase(),
                        };
                        t.fks.push(Fk {
                            cols: vec![col.clone()],
                            table: tk,
                            refs: segs.last().map(|x| x.to_string()).into_iter().collect(),
                        });
                    } else {
                        // ForeignKey(Model.id): the model's table is not known by its name
                    }
                    continue;
                }
                if ty.is_empty() {
                    ty = py_type(p.split('(').next().unwrap_or(p));
                }
            }
            let pk = kwarg(&args, "primary_key").is_some_and(|v| v == "True");
            let nullable = match kwarg(&args, "nullable") {
                Some(v) => v == "True",
                None => !pk,
            };
            if pk {
                t.pk.push(col.clone());
            }
            if kwarg(&args, "unique").is_some_and(|v| v == "True") {
                t.uniques.push(Uniq {
                    name: None,
                    cols: vec![col.clone()],
                    pred: None,
                    at: loc.clone(),
                });
            }
            t.put_col(Col {
                name: col,
                ty,
                nullable,
                has_default: kwarg(&args, "default").is_some()
                    || kwarg(&args, "server_default").is_some(),
                at: loc,
                ..Col::default()
            });
        }
        // Index(None, 'a', 'b', unique=True, postgresql_where=db.text('...'))
        let mut rest = args_text.as_str();
        while let Some(i) = rest.find("Index(") {
            let o = i + 5;
            let Some((a, end)) = balanced(rest, o, b'(', b')') else {
                break;
            };
            if kwarg(&a, "unique").is_some_and(|v| v == "True") {
                let parts = split_top(&a);
                let cols: Vec<String> = parts
                    .iter()
                    .skip(1)
                    .filter(|p| !p.contains('='))
                    .filter_map(|p| first_str(p))
                    .collect();
                let pred = kwarg(&a, "postgresql_where").and_then(|w| first_str(&w));
                if !cols.is_empty() {
                    t.uniques.push(Uniq {
                        name: None,
                        cols,
                        pred,
                        at: t.at.clone(),
                    });
                }
            }
            rest = &rest[end..];
        }
        let mut rest = args_text.as_str();
        while let Some(i) = rest.find("UniqueConstraint(") {
            let o = i + "UniqueConstraint".len();
            let Some((a, end)) = balanced(rest, o, b'(', b')') else {
                break;
            };
            let cols: Vec<String> = split_top(&a)
                .iter()
                .filter(|p| !p.contains('='))
                .filter_map(|p| first_str(p))
                .collect();
            if !cols.is_empty() {
                t.uniques.push(Uniq {
                    name: None,
                    cols,
                    pred: None,
                    at: t.at.clone(),
                });
            }
            rest = &rest[end..];
        }
        if t.cols.is_empty() {
            continue;
        }
        s.put(t);
        n += 1;
    }
    n
}

/// The top-level comma-separated parts of an argument list.
pub fn split_top(args: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    let mut q: Option<char> = None;
    for c in args.chars() {
        match q {
            Some(x) if c == x => q = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => q = Some(c),
            None if "([{".contains(c) => depth += 1,
            None if ")]}".contains(c) => depth -= 1,
            None if c == ',' && depth == 0 => {
                out.push(String::new());
                continue;
            }
            None => {}
        }
        out.last_mut().expect("one").push(c);
    }
    out.into_iter().filter(|x| !x.trim().is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laravel_create_table_and_up_only() {
        let mut s = Schema::default();
        laravel(
            &mut s,
            "return new class extends Migration {\n public function up(): void {\n  Schema::create('form_submissions', function (Blueprint $table) use ($driver): void {\n    $table->id();\n    $table->foreignIdFor(\\App\\Models\\Forms\\Form::class, 'form_id');\n    $table->timestamps();\n  });\n }\n public function down(): void { Schema::dropIfExists('form_submissions'); }\n};",
            "m1.php",
        );
        laravel(
            &mut s,
            "public function up(): void {\n Schema::table('forms', function (Blueprint $table): void {\n  $table->integer('max_submissions_count')->nullable()->default(null);\n });\n}\npublic function down(): void {\n Schema::table('forms', function (Blueprint $table): void {\n  $table->dropColumn('max_submissions_count');\n });\n}",
            "m2.php",
        );
        laravel(
            &mut s,
            "public function up(): void {\n Schema::create('old_name', function (Blueprint $table) {\n  $table->id();\n });\n Schema::rename('old_name', 'new_name');\n Schema::create('gone', function (Blueprint $table) {\n  $table->id();\n });\n Schema::dropIfExists('gone');\n}\n",
            "m3.php",
        );
        assert!(
            s.table("new_name").is_some()
                && s.table("old_name").is_none()
                && s.table("gone").is_none()
        );
        let t = s.table("form_submissions").unwrap();
        assert_eq!(t.pk, vec!["id"]);
        assert_eq!(t.fks[0].table, "forms");
        assert_eq!(t.fks[0].cols, vec!["form_id"]);
        let f = s.table("forms").unwrap();
        let c = f.col("max_submissions_count").unwrap();
        assert!(c.nullable);
        assert_eq!(c.ty, "int");
        assert_eq!(c.at.line, 3);
    }

    #[test]
    fn django_models() {
        let mut s = Schema::default();
        django(
            &mut s,
            "from django.db import models\n\nclass ApiCall(models.Model):\n    idempotency_key = models.CharField(max_length=190, db_index=True)\n    locked = models.DateTimeField(null=True)\n    response_code = models.PositiveIntegerField()\n\n    class Meta:\n        unique_together = (('idempotency_key', 'auth_hash'),)\n\nclass Voucher(LoggedModel):\n    event = models.ForeignKey('Event', on_delete=models.CASCADE)\n    max_usages = models.PositiveIntegerField(default=1)\n    redeemed = models.PositiveIntegerField(default=0)\n",
            "shop/api/models.py",
            "shopapi",
        );
        let t = s.table("shopapi_apicall").unwrap();
        assert!(t.col("locked").unwrap().nullable);
        assert!(t.col("response_code").unwrap().unsigned);
        assert_eq!(t.uniques[0].cols, vec!["idempotency_key", "auth_hash"]);
        let v = s.table("shopapi_voucher").unwrap();
        assert_eq!(v.fks[0].table, "shopapi_event");
        assert!(v.col("event_id").is_some());
    }

    #[test]
    fn sqlalchemy_models() {
        let mut s = Schema::default();
        sqlalchemy(
            &mut s,
            "class Registration(db.Model):\n    __tablename__ = 'registrations'\n    __table_args__ = (db.Index(None, 'registration_form_id', 'user_id', unique=True,\n                               postgresql_where=db.text('NOT is_deleted AND (state NOT IN (3, 4))')),\n                      {'schema': 'event_registration'})\n\n    id = db.Column(\n        db.Integer,\n        primary_key=True\n    )\n    registration_form_id = db.Column(\n        db.Integer,\n        db.ForeignKey('event_registration.forms.id'),\n        index=True,\n        nullable=False\n    )\n    registration_limit = db.Column(\n        db.Integer,\n        nullable=True\n    )\n",
            "m.py",
        );
        let t = s.table("event_registration.registrations").unwrap();
        assert_eq!(t.pk, vec!["id"]);
        assert_eq!(t.fks[0].table, "event_registration.forms");
        assert!(!t.col("registration_form_id").unwrap().nullable);
        assert!(t.col("registration_limit").unwrap().nullable);
        assert_eq!(
            t.uniques[0].pred.as_deref(),
            Some("NOT is_deleted AND (state NOT IN (3, 4))")
        );
        assert_eq!(t.col("registration_limit").unwrap().at.line, 17);
    }
}
