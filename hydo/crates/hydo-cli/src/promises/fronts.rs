//! More front ends of promise mining (Milestone 562, tentative number): the schema declarations
//! of CodeIgniter migrations, Rails (`db/schema.rb` and `db/migrate/`), Knex, Kysely and
//! Sequelize migrations, TypeORM and Doctrine entities, Prisma schemas, Drizzle tables, Go
//! structs with GORM or xorm tags, and Ecto migrations. Each fills the schema model of
//! `schema.rs` from text, without running the code.

use super::mine::snake;
use super::orm::{balanced, first_str, line_at, plural, split_top, strs, up_part};
use super::schema::{Col, Fk, Loc, Schema, Table, Uniq};

// ---------------------------------------------------------------- shared helpers

/// A column of a front end: the type as the framework names it, lower case.
fn col(name: &str, ty: &str, nullable: bool, has_default: bool, at: &Loc) -> Col {
    Col {
        // a name quoted for the database inside the framework's string (Doctrine's '`user`')
        name: name.trim_matches(|c| c == '`' || c == '"').to_string(),
        ty: ty.to_lowercase(),
        nullable,
        has_default,
        at: at.clone(),
        ..Col::default()
    }
}

/// `key: value`, `key => value` or `key = value` at the top level of `args` (an options object,
/// a PHP array, Ruby keyword arguments): the value's text.
pub fn opt(args: &str, key: &str) -> Option<String> {
    for part in split_top(args) {
        let p = part.trim().trim_start_matches(['{', '[']).trim();
        for sep in ["=>", ":", "="] {
            if let Some(i) = p.find(sep) {
                let k = p[..i]
                    .trim()
                    .trim_matches(|c| c == '\'' || c == '"' || c == ':' || c == '$');
                if k == key {
                    return Some(p[i + sep.len()..].trim().to_string());
                }
                break;
            }
        }
    }
    None
}

fn truthy(v: Option<String>) -> bool {
    v.is_some_and(|v| matches!(v.trim(), "true" | "True" | "TRUE" | "1" | "yes"))
}

/// Every call `name(` in `text` from `at`: (the position of the name, the arguments, the index
/// after the call).
fn calls<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = (usize, String, usize)> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || loop {
        let i = text[from..].find(name).map(|x| x + from)?;
        from = i + name.len();
        let before = text[..i].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let open = i + name.len();
        if text.as_bytes().get(open) != Some(&b'(') {
            continue;
        }
        if let Some((args, end)) = balanced(text, open, b'(', b')') {
            from = end;
            return Some((i, args, end));
        }
    })
}

fn loc(file: &str, text: &str, pos: usize) -> Loc {
    Loc {
        file: file.to_string(),
        line: line_at(text, pos),
    }
}

/// A table of a front end, new or the one declared before.
fn table_of(s: &Schema, name: &str, at: &Loc, source: &'static str) -> Table {
    s.table(name).cloned().unwrap_or_else(|| Table {
        name: name.to_string(),
        at: at.clone(),
        source,
        ..Table::default()
    })
}

/// Put a table that a front end changed: a table of that name is replaced.
fn replace(s: &mut Schema, t: Table) {
    match s.table_mut(&t.name) {
        Some(old) => *old = t,
        None => s.tables.push(t),
    }
}

// ---------------------------------------------------------------- CodeIgniter

/// The fields of a CodeIgniter `add_field([...])` array: each `'name' => [options]`.
fn ci_fields(arr: &str, at: &Loc) -> Vec<(Col, bool)> {
    let mut out = Vec::new();
    for part in split_top(arr) {
        let p = part.trim();
        let Some(i) = p.find("=>") else { continue };
        let Some(name) = first_str(&p[..i]) else {
            continue;
        };
        let v = p[i + 2..].trim();
        let Some(o) = v.find(['[', '(']) else {
            continue;
        };
        let close = if v.as_bytes()[o] == b'[' { b']' } else { b')' };
        let Some((inner, _)) = balanced(v, o, v.as_bytes()[o], close) else {
            continue;
        };
        let ty = opt(&inner, "type")
            .and_then(|t| first_str(&t))
            .unwrap_or_default();
        let mut c = col(
            opt(&inner, "name")
                .and_then(|n| first_str(&n))
                .as_deref()
                .unwrap_or(&name),
            &ty,
            truthy(opt(&inner, "null")),
            opt(&inner, "default").is_some() || truthy(opt(&inner, "auto_increment")),
            at,
        );
        c.unsigned = truthy(opt(&inner, "unsigned"));
        let auto = truthy(opt(&inner, "auto_increment"));
        // the old name of a column that `modify_column` renames
        if c.name != name {
            c.check = Some(format!("hydo-renamed-from:{name}"));
        }
        out.push((c, auto));
    }
    out
}

/// The text of the array that `$var = [...]` assigns last before `pos`.
fn php_var_array(text: &str, var: &str, pos: usize) -> Option<String> {
    let pat = format!("{var} = ");
    let i = text[..pos].rfind(&pat)?;
    let rest = &text[i + pat.len()..];
    let o = rest.find(['[', '('])?;
    let close = if rest.as_bytes()[o] == b'[' {
        b']'
    } else {
        b')'
    };
    balanced(rest, o, rest.as_bytes()[o], close).map(|x| x.0)
}

/// A CodeIgniter migration (`$this->dbforge`): `add_field`, `add_key`, `create_table`,
/// `add_column`, `modify_column`, `drop_column`, `rename_table`, `drop_table` in `up()`. The
/// tables get CodeIgniter's prefix (`dbprefix`).
pub fn codeigniter(s: &mut Schema, text: &str, file: &str) -> usize {
    let text = up_part(text);
    let mut n = 0;
    let mut fields: Vec<(Col, bool)> = Vec::new();
    let mut pk: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(k) = text[at..].find("dbforge->").map(|x| x + at) {
        at = k + 9;
        let rest = &text[at..];
        let Some(p) = rest.find('(') else { break };
        let method = rest[..p].trim().to_string();
        if !method
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let Some((args, end)) = balanced(&text, at + p, b'(', b')') else {
            continue;
        };
        at = end;
        let l = loc(file, &text, k);
        let parts = split_top(&args);
        let first = parts
            .first()
            .map(|x| x.trim().to_string())
            .unwrap_or_default();
        let arr = |x: &str| -> Option<String> {
            let x = x.trim();
            if x.starts_with('[') || x.starts_with("array(") {
                let o = x.find(['[', '('])?;
                let close = if x.as_bytes()[o] == b'[' { b']' } else { b')' };
                balanced(x, o, x.as_bytes()[o], close).map(|v| v.0)
            } else if x.starts_with('$') {
                php_var_array(&text, x, k)
            } else {
                None
            }
        };
        match method.as_str() {
            "add_field" => {
                if let Some(a) = arr(&first) {
                    fields.extend(ci_fields(&a, &l));
                } else if let Some(sv) = first_str(&first) {
                    if sv == "id" {
                        fields.push((col("id", "int", false, true, &l), true));
                    }
                }
            }
            "add_key" => {
                let primary = parts
                    .get(1)
                    .is_some_and(|x| x.trim() == "true" || x.trim() == "TRUE");
                if primary {
                    pk.extend(strs(&first));
                }
            }
            "create_table" => {
                let Some(name) = first_str(&first) else {
                    continue;
                };
                let mut t = Table {
                    name: name.clone(),
                    prefixed: true,
                    at: l.clone(),
                    source: "codeigniter",
                    ..Table::default()
                };
                for (c, auto) in fields.drain(..) {
                    if auto && pk.is_empty() {
                        pk.push(c.name.clone());
                    }
                    t.put_col(c);
                }
                t.pk = std::mem::take(&mut pk);
                s.put(t);
                n += 1;
            }
            "add_column" | "modify_column" => {
                let Some(name) = first_str(&first) else {
                    continue;
                };
                let Some(a) = parts.get(1).and_then(|x| arr(x)) else {
                    continue;
                };
                let mut t = table_of(s, &name, &l, "codeigniter");
                t.prefixed = true;
                for (mut c, _) in ci_fields(&a, &l) {
                    if let Some(old) = c
                        .check
                        .take()
                        .and_then(|x| x.strip_prefix("hydo-renamed-from:").map(str::to_string))
                    {
                        t.cols.retain(|x| !x.name.eq_ignore_ascii_case(&old));
                    }
                    t.put_col(c);
                }
                replace(s, t);
                n += 1;
            }
            "drop_column" => {
                if let (Some(tn), Some(cn)) =
                    (first_str(&first), parts.get(1).and_then(|x| first_str(x)))
                {
                    if let Some(t) = s.table_mut(&tn) {
                        t.cols.retain(|c| !c.name.eq_ignore_ascii_case(&cn));
                    }
                }
            }
            "rename_table" => {
                if let (Some(a), Some(b)) =
                    (first_str(&first), parts.get(1).and_then(|x| first_str(x)))
                {
                    if let Some(t) = s.table_mut(&a) {
                        t.name = b;
                    }
                }
            }
            "drop_table" => {
                if let Some(a) = first_str(&first) {
                    s.drop_table(&a);
                }
            }
            _ => {}
        }
    }
    n
}

// ---------------------------------------------------------------- Rails

/// Ruby's `:name` or `"name"` as a name.
fn rb_name(x: &str) -> Option<String> {
    let x = x.trim();
    if let Some(r) = x.strip_prefix(':') {
        let n: String = r
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        return (!n.is_empty()).then_some(n);
    }
    first_str(x)
}

/// The names of `[:a, :b]`, `["a", "b"]` or one name.
fn rb_names(x: &str) -> Vec<String> {
    let x = x.trim();
    if let Some(inner) = x.strip_prefix('[') {
        let inner = inner.split(']').next().unwrap_or("");
        return inner.split(',').filter_map(rb_name).collect();
    }
    rb_name(x).into_iter().collect()
}

/// Ruby keyword arguments `null: false`, `default: 0`: the value of `key`.
fn rb_opt(args: &[String], key: &str) -> Option<String> {
    let pat = format!("{key}:");
    args.iter().find_map(|a| {
        let a = a.trim();
        a.strip_prefix(&pat)
            .map(|v| v.trim().to_string())
            .or_else(|| {
                a.strip_prefix(&format!(":{key} =>"))
                    .map(|v| v.trim().to_string())
            })
    })
}

/// The arguments of a Ruby call without parentheses: the rest of the line, split at its commas.
fn rb_args(line: &str) -> Vec<String> {
    let l = line.trim();
    let l = l
        .strip_prefix('(')
        .and_then(|x| x.strip_suffix(')'))
        .unwrap_or(l);
    split_top(l)
}

/// One `t.<type> "name", options` line of a `create_table` block, or `t.index`, `t.references`,
/// `t.timestamps`.
fn rails_line(t: &mut Table, method: &str, args: &[String], l: &Loc) {
    let first = args.first().map(String::as_str).unwrap_or("");
    match method {
        "timestamps" => {
            for n in ["created_at", "updated_at"] {
                t.put_col(col(
                    n,
                    "datetime",
                    rb_opt(args, "null").as_deref() != Some("false"),
                    false,
                    l,
                ));
            }
        }
        "index" => {
            if truthy(rb_opt(args, "unique")) {
                let pred = rb_opt(args, "where").and_then(|w| first_str(&w));
                t.uniques.push(Uniq {
                    name: rb_opt(args, "name").and_then(|w| first_str(&w)),
                    cols: rb_names(first),
                    pred,
                    at: l.clone(),
                });
            }
        }
        "references" | "belongs_to" => {
            for n in rb_names(first) {
                let ty = if rb_opt(args, "type").is_some_and(|v| v.contains("uuid")) {
                    "uuid"
                } else {
                    "bigint"
                };
                let cn = format!("{n}_id");
                t.put_col(col(
                    &cn,
                    ty,
                    rb_opt(args, "null").as_deref() != Some("false"),
                    false,
                    l,
                ));
                t.fks.push(Fk {
                    cols: vec![cn],
                    table: plural(&n),
                    refs: Vec::new(),
                });
            }
        }
        "remove" | "remove_column" => {
            for n in rb_names(first) {
                t.cols.retain(|c| c.name != n);
            }
        }
        "rename" => {
            if let (Some(a), Some(b)) = (rb_name(first), args.get(1).and_then(|x| rb_name(x))) {
                if let Some(c) = t.cols.iter_mut().find(|c| c.name == a) {
                    c.name = b;
                }
            }
        }
        ty => {
            if matches!(ty, "column") {
                if let (Some(n), Some(ty)) = (rb_name(first), args.get(1).and_then(|x| rb_name(x)))
                {
                    let mut c = col(
                        &n,
                        &ty,
                        rb_opt(args, "null").as_deref() != Some("false"),
                        rb_opt(args, "default").is_some(),
                        l,
                    );
                    c.array = truthy(rb_opt(args, "array"));
                    t.put_col(c);
                }
                return;
            }
            for n in rb_names(first) {
                let mut c = col(
                    &n,
                    ty,
                    rb_opt(args, "null").as_deref() != Some("false"),
                    rb_opt(args, "default").is_some(),
                    l,
                );
                c.array = truthy(rb_opt(args, "array"));
                if ty.contains("int") && rb_opt(args, "unsigned").is_some_and(|v| v == "true") {
                    c.unsigned = true;
                }
                t.put_col(c);
            }
        }
    }
}

/// Rails' `db/schema.rb` and the migrations of `db/migrate/`: `create_table` blocks, and
/// `add_column`, `remove_column`, `rename_column`, `add_index`, `add_reference`,
/// `add_foreign_key`, `rename_table`, `drop_table` lines.
pub fn rails(s: &mut Schema, text: &str, file: &str) -> usize {
    let text =
        if text.contains("def down") && (text.contains("def up") || text.contains("def change")) {
            up_part(text)
        } else {
            text.to_string()
        };
    let lines: Vec<&str> = text.lines().collect();
    let mut n = 0;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i].trim();
        let at = Loc {
            file: file.to_string(),
            line: i + 1,
        };
        if let Some(rest) = l
            .strip_prefix("create_table")
            .or_else(|| l.strip_prefix("change_table"))
        {
            let create = l.starts_with("create_table");
            let head = rest.split(" do").next().unwrap_or(rest);
            let args = rb_args(head);
            let Some(name) = args.first().and_then(|x| rb_name(x)) else {
                i += 1;
                continue;
            };
            let mut t = if create {
                Table {
                    name: name.clone(),
                    at: at.clone(),
                    source: "rails",
                    ..Table::default()
                }
            } else {
                table_of(s, &name, &at, "rails")
            };
            if create {
                let id = rb_opt(&args, "id");
                if id.as_deref() != Some("false") {
                    let pkn = rb_opt(&args, "primary_key")
                        .and_then(|x| rb_name(&x))
                        .unwrap_or_else(|| "id".into());
                    let ty = if id.as_deref().is_some_and(|v| v.contains("uuid")) {
                        "uuid"
                    } else {
                        "bigint"
                    };
                    t.put_col(col(&pkn, ty, false, true, &at));
                    t.pk = vec![pkn];
                }
            }
            // the block's variable: `do |t|`
            let var = rest
                .split('|')
                .nth(1)
                .map(|v| v.trim().to_string())
                .unwrap_or_else(|| "t".into());
            let pre = format!("{var}.");
            i += 1;
            while i < lines.len() {
                let x = lines[i].trim();
                if x == "end" {
                    break;
                }
                if let Some(r) = x.strip_prefix(&pre) {
                    let m: String = r
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    let args = rb_args(&r[m.len()..]);
                    rails_line(
                        &mut t,
                        &m,
                        &args,
                        &Loc {
                            file: file.to_string(),
                            line: i + 1,
                        },
                    );
                }
                i += 1;
            }
            if create {
                s.put(t);
            } else {
                replace(s, t);
            }
            n += 1;
            i += 1;
            continue;
        }
        let m: String = l
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let args = rb_args(&l[m.len()..]);
        let tname = args.first().and_then(|x| rb_name(x));
        match (m.as_str(), tname) {
            ("add_column", Some(tn)) => {
                if let Some(t) = s.table_mut(&tn) {
                    let rest: Vec<String> = args[1..].to_vec();
                    rails_line(t, "column", &rest, &at);
                    n += 1;
                }
            }
            ("remove_column", Some(tn)) => {
                if let (Some(t), Some(c)) = (s.table_mut(&tn), args.get(1).and_then(|x| rb_name(x)))
                {
                    t.cols.retain(|x| x.name != c);
                }
            }
            ("rename_column", Some(tn)) => {
                if let (Some(t), Some(a), Some(b)) = (
                    s.table_mut(&tn),
                    args.get(1).and_then(|x| rb_name(x)),
                    args.get(2).and_then(|x| rb_name(x)),
                ) {
                    if let Some(c) = t.cols.iter_mut().find(|c| c.name == a) {
                        c.name = b;
                    }
                }
            }
            ("add_index", Some(tn)) => {
                if let Some(t) = s.table_mut(&tn) {
                    let rest: Vec<String> = args[1..].to_vec();
                    rails_line(t, "index", &rest, &at);
                }
            }
            ("add_reference" | "add_belongs_to", Some(tn)) => {
                if let Some(t) = s.table_mut(&tn) {
                    let rest: Vec<String> = args[1..].to_vec();
                    rails_line(t, "references", &rest, &at);
                }
            }
            ("add_foreign_key", Some(tn)) => {
                if let (Some(t), Some(to)) =
                    (s.table_mut(&tn), args.get(1).and_then(|x| rb_name(x)))
                {
                    let c = rb_opt(&args, "column")
                        .and_then(|x| rb_name(&x))
                        .unwrap_or_else(|| format!("{}_id", super::mine::singular(&to)));
                    t.fks.push(Fk {
                        cols: vec![c],
                        table: to,
                        refs: Vec::new(),
                    });
                }
            }
            ("rename_table", Some(tn)) => {
                if let (Some(t), Some(b)) = (s.table_mut(&tn), args.get(1).and_then(|x| rb_name(x)))
                {
                    t.name = b;
                }
            }
            ("drop_table", Some(tn)) => s.drop_table(&tn),
            _ => {}
        }
        i += 1;
    }
    n
}

/// The `enum` declarations of a Rails model: the codes whose names say that a row no longer
/// counts (`enum status: { open: 0, canceled: 2 }`), for its table (`self.table_name`, else the
/// class's name in snake case, plural).
pub fn rails_enums(s: &mut Schema, text: &str) {
    let Some(class) = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("class "))
        .map(|r| r.split(['<', ' ']).next().unwrap_or("").trim().to_string())
    else {
        return;
    };
    let table = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("self.table_name ="))
        .and_then(first_str)
        .unwrap_or_else(|| plural(&snake(class.rsplit("::").next().unwrap_or(&class))));
    for l in text.lines() {
        let l = l.trim();
        let Some(r) = l.strip_prefix("enum ") else {
            continue;
        };
        // `enum status: {...}` or `enum :status, {...}`
        let (col, rest) = if let Some(x) = r.strip_prefix(':') {
            let n: String = x
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let rest = x[n.len()..].trim_start_matches([',', ' ']).to_string();
            (n, rest)
        } else {
            let n: String = r
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let rest = r[n.len()..].trim_start_matches([':', ' ']).to_string();
            (n, rest)
        };
        let Some(o) = rest.find(['{', '[']) else {
            continue;
        };
        let close = if rest.as_bytes()[o] == b'{' {
            b'}'
        } else {
            b']'
        };
        let Some((inner, _)) = balanced(&rest, o, rest.as_bytes()[o], close) else {
            continue;
        };
        let mut dead = Vec::new();
        for (i, p) in split_top(&inner).iter().enumerate() {
            let p = p.trim();
            let (k, v) = match p.split_once(':') {
                Some((k, v)) if !k.is_empty() && !k.starts_with(':') => {
                    (k.trim().trim_matches('"').to_string(), v.trim().to_string())
                }
                _ => (p.trim_start_matches(':').to_string(), i.to_string()),
            };
            let named_dead = k
                .to_lowercase()
                .split('_')
                .any(|w| super::orm::DEAD_WORDS.contains(&w));
            if named_dead {
                dead.push(first_str(&v).unwrap_or(v));
            }
        }
        if !dead.is_empty() && !col.is_empty() {
            s.dead_later.push((table.clone(), col, dead));
        }
    }
}

// ---------------------------------------------------------------- JavaScript: Knex, Kysely, Sequelize, TypeORM migrations

/// A chain of calls after `at`: `.name(args)` repeated (with `.name` without parentheses too):
/// (name, args) each, and the index after the last.
fn chain(text: &str, mut at: usize) -> (Vec<(String, String)>, usize) {
    let b = text.as_bytes();
    let mut out = Vec::new();
    loop {
        let mut i = at;
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'.' {
            break;
        }
        i += 1;
        let start = i;
        while i < b.len() && ((b[i] as char).is_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
            i += 1;
        }
        let name = text[start..i].to_string();
        if name.is_empty() {
            break;
        }
        if b.get(i) == Some(&b'(') {
            match balanced(text, i, b'(', b')') {
                Some((args, end)) => {
                    out.push((name, args));
                    at = end;
                }
                None => break,
            }
        } else {
            out.push((name, String::new()));
            at = i;
        }
    }
    (out, at)
}

/// A JavaScript function's body and its first parameter: `(t) => { ... }`,
/// `function (table) { ... }`, `async (t) => {...}`.
fn js_fn(args: &str) -> Option<(String, String)> {
    let arrow = args.find("=>");
    let func = args.find("function");
    let head_end = match (arrow, func) {
        (Some(a), _) => a,
        (None, Some(f)) => args[f..].find('{').map(|x| x + f)?,
        _ => return None,
    };
    let head = &args[..head_end];
    let param: String = head
        .rsplit('(')
        .next()
        .unwrap_or(head)
        .split([')', ',', ':'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches("async")
        .trim()
        .to_string();
    let param = if param.is_empty() {
        head.trim().trim_start_matches("async").trim().to_string()
    } else {
        param
    };
    let o = args[head_end..].find('{').map(|x| x + head_end)?;
    let (body, _) = balanced(args, o, b'{', b'}')?;
    (!param.is_empty()
        && param
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$'))
    .then_some((param, body))
}

const KNEX_TYPES: &[&str] = &[
    "increments",
    "bigIncrements",
    "integer",
    "bigInteger",
    "bigint",
    "smallint",
    "tinyint",
    "mediumint",
    "text",
    "string",
    "float",
    "double",
    "decimal",
    "boolean",
    "date",
    "datetime",
    "time",
    "timestamp",
    "binary",
    "enum",
    "enu",
    "json",
    "jsonb",
    "uuid",
    "specificType",
];

/// The statements of a Knex `createTable`/`alterTable` callback: `t.<type>('name')` with its
/// chain.
fn knex_body(t: &mut Table, var: &str, body: &str, text: &str, body_at: usize, file: &str) {
    let pre = format!("{var}.");
    let mut from = 0;
    while let Some(i) = body[from..].find(&pre).map(|x| x + from) {
        from = i + pre.len();
        if body[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
        {
            continue;
        }
        let (calls_, end) = chain(body, i + var.len());
        from = end.max(from);
        let Some((m, args)) = calls_.first() else {
            continue;
        };
        let l = loc(file, text, body_at + i);
        let names = strs(args);
        let rest = &calls_[1..];
        let has = |n: &str| rest.iter().any(|(x, _)| x == n);
        match m.as_str() {
            "timestamps" => {
                for n in ["created_at", "updated_at"] {
                    t.put_col(col(n, "timestamp", true, false, &l));
                }
            }
            "unique" => t.uniques.push(Uniq {
                name: None,
                cols: names,
                pred: None,
                at: l,
            }),
            "primary" => t.pk = names,
            "dropColumn" | "dropColumns" => {
                for n in names {
                    t.cols.retain(|c| c.name != n);
                }
            }
            "renameColumn" if names.len() == 2 => {
                if let Some(c) = t.cols.iter_mut().find(|c| c.name == names[0]) {
                    c.name = names[1].clone();
                }
            }
            "foreign" => {
                if let (Some(c), Some((_, r))) =
                    (names.first(), rest.iter().find(|(x, _)| x == "references"))
                {
                    let target = rest
                        .iter()
                        .find(|(x, _)| x == "inTable")
                        .and_then(|(_, a)| first_str(a))
                        .or_else(|| {
                            first_str(r).and_then(|x| x.split_once('.').map(|p| p.0.to_string()))
                        });
                    if let Some(tn) = target {
                        t.fks.push(Fk {
                            cols: vec![c.clone()],
                            table: tn.to_lowercase(),
                            refs: Vec::new(),
                        });
                    }
                }
            }
            ty if KNEX_TYPES.contains(&ty) => {
                let auto = ty == "increments" || ty == "bigIncrements";
                let name = names.first().cloned().unwrap_or_else(|| "id".into());
                let (ty, array) = if ty == "specificType" {
                    let st = names.get(1).cloned().unwrap_or_default().to_lowercase();
                    (st.trim_end_matches("[]").to_string(), st.ends_with("[]"))
                } else {
                    (ty.to_lowercase(), false)
                };
                let mut c = col(
                    &name,
                    if auto { "int" } else { &ty },
                    !has("notNullable") && !auto && !has("primary"),
                    auto || has("defaultTo"),
                    &l,
                );
                c.array = array;
                c.unsigned = auto || has("unsigned");
                if auto || has("primary") {
                    t.pk = vec![name.clone()];
                }
                if has("unique") {
                    t.uniques.push(Uniq {
                        name: None,
                        cols: vec![name.clone()],
                        pred: None,
                        at: l.clone(),
                    });
                }
                if let Some((_, r)) = rest.iter().find(|(x, _)| x == "references") {
                    let target = rest
                        .iter()
                        .find(|(x, _)| x == "inTable")
                        .and_then(|(_, a)| first_str(a))
                        .or_else(|| {
                            first_str(r).and_then(|x| x.split_once('.').map(|p| p.0.to_string()))
                        });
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
            _ => {}
        }
    }
}

/// One Kysely column: `.addColumn('name', 'type', (c) => c.notNull()...)`.
fn kysely_col(t: &mut Table, args: &str, l: &Loc) {
    let parts = split_top(args);
    let (Some(name), Some(ty)) = (
        parts.first().and_then(|x| first_str(x)),
        parts.get(1).map(|x| {
            first_str(x).unwrap_or_else(|| {
                // sql`integer[]`
                x.split('`').nth(1).unwrap_or("").to_string()
            })
        }),
    ) else {
        return;
    };
    let opts = parts.get(2).cloned().unwrap_or_default();
    let tyl = ty.to_lowercase();
    let base = tyl.split('(').next().unwrap_or("").trim().to_string();
    let mut c = col(
        &name,
        base.trim_end_matches("[]"),
        !opts.contains(".notNull(") && !opts.contains(".primaryKey("),
        opts.contains(".defaultTo(")
            || base.contains("serial")
            || opts.contains(".generatedAlwaysAsIdentity("),
        l,
    );
    c.array = base.ends_with("[]");
    if opts.contains(".primaryKey(") {
        t.pk = vec![name.clone()];
    }
    if opts.contains(".unique(") {
        t.uniques.push(Uniq {
            name: None,
            cols: vec![name.clone()],
            pred: None,
            at: l.clone(),
        });
    }
    if let Some(i) = opts.find(".references(") {
        if let Some(r) = first_str(&opts[i..]) {
            if let Some((tn, _)) = r.split_once('.') {
                t.fks.push(Fk {
                    cols: vec![name.clone()],
                    table: tn.to_lowercase(),
                    refs: Vec::new(),
                });
            }
        }
    }
    t.put_col(c);
}

/// A Sequelize column: `name: { type: DataTypes.INTEGER, allowNull: false, ... }`.
fn sequelize_col(t: &mut Table, name: &str, spec: &str, l: &Loc) {
    let ty = opt(spec, "type").unwrap_or_else(|| spec.to_string());
    let tyl = ty.to_lowercase();
    let array = tyl.contains(".array(");
    let base = tyl
        .rsplit('.')
        .next()
        .unwrap_or("")
        .split(['(', ')'])
        .next()
        .unwrap_or("")
        .to_string();
    let base = if array {
        tyl.split(".array(")
            .nth(1)
            .unwrap_or("")
            .rsplit('.')
            .next()
            .unwrap_or("")
            .split(['(', ')'])
            .next()
            .unwrap_or("")
            .to_string()
    } else {
        base
    };
    let pk = truthy(opt(spec, "primaryKey"));
    let mut c = col(
        name,
        &base,
        opt(spec, "allowNull").is_none_or(|v| v.trim() != "false") && !pk,
        opt(spec, "defaultValue").is_some() || truthy(opt(spec, "autoIncrement")),
        l,
    );
    c.array = array;
    c.quoted = name.chars().any(|ch| ch.is_uppercase());
    if pk {
        t.pk = vec![name.to_string()];
    }
    if truthy(opt(spec, "unique")) {
        t.uniques.push(Uniq {
            name: None,
            cols: vec![name.to_string()],
            pred: None,
            at: l.clone(),
        });
    }
    if let Some(r) = opt(spec, "references") {
        if let Some(m) = opt(r.trim_start_matches('{').trim_end_matches('}'), "model")
            .and_then(|m| first_str(&m))
        {
            t.fks.push(Fk {
                cols: vec![name.to_string()],
                table: m.to_lowercase(),
                refs: Vec::new(),
            });
        }
    }
    t.put_col(c);
}

/// The `name: {...}` pairs of an object literal.
fn js_object(obj: &str) -> Vec<(String, String)> {
    split_top(obj)
        .into_iter()
        .filter_map(|p| {
            let p = p.trim();
            let i = p.find(':')?;
            let k = p[..i]
                .trim()
                .trim_matches(|c| c == '\'' || c == '"' || c == '`');
            if k.is_empty() || !k.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return None;
            }
            Some((k.to_string(), p[i + 1..].trim().to_string()))
        })
        .collect()
}

/// TypeORM's `new Table({ name, columns: [...] })` of a migration.
fn typeorm_table(t: &mut Table, spec: &str, l: &Loc) {
    if let Some(cols) = opt(spec, "columns") {
        let inner = cols.trim().trim_start_matches('[').trim_end_matches(']');
        for c in split_top(inner) {
            let c = c.trim().trim_start_matches('{').trim_end_matches('}');
            typeorm_column(t, c, l);
        }
    }
    for key in ["uniques", "indices"] {
        if let Some(v) = opt(spec, key) {
            for u in split_top(v.trim().trim_start_matches('[').trim_end_matches(']')) {
                let u = u.trim().trim_start_matches('{').trim_end_matches('}');
                if key == "indices" && !truthy(opt(u, "isUnique")) {
                    continue;
                }
                if let Some(cn) = opt(u, "columnNames") {
                    t.uniques.push(Uniq {
                        name: None,
                        cols: strs(&cn),
                        pred: opt(u, "where").and_then(|w| first_str(&w)),
                        at: l.clone(),
                    });
                }
            }
        }
    }
}

/// One column object of TypeORM's `Table` or `TableColumn`.
fn typeorm_column(t: &mut Table, c: &str, l: &Loc) {
    let Some(name) = opt(c, "name").and_then(|n| first_str(&n)) else {
        return;
    };
    let ty = opt(c, "type")
        .and_then(|x| first_str(&x))
        .unwrap_or_default();
    let pk = truthy(opt(c, "isPrimary"));
    let mut col_ = col(
        &name,
        &ty,
        truthy(opt(c, "isNullable")),
        opt(c, "default").is_some() || truthy(opt(c, "isGenerated")),
        l,
    );
    col_.array = truthy(opt(c, "isArray"));
    col_.quoted = name.chars().any(|ch| ch.is_uppercase());
    if pk {
        t.pk.push(name.clone());
    }
    if truthy(opt(c, "isUnique")) {
        t.uniques.push(Uniq {
            name: None,
            cols: vec![name.clone()],
            pred: None,
            at: l.clone(),
        });
    }
    t.put_col(col_);
}

/// Knex, Kysely, Sequelize and TypeORM migrations of one JavaScript or TypeScript file: the
/// tables their schema builders create and change, in `up`.
pub fn js_migrations(s: &mut Schema, text: &str, file: &str) -> usize {
    let text = up_part(text);
    let mut n = 0;
    let mut events: Vec<(usize, &'static str)> = Vec::new();
    for kw in [
        "createTable",
        "createTableIfNotExists",
        "alterTable",
        "table",
        "addColumn",
        "removeColumn",
        "dropColumn",
        "renameColumn",
        "renameTable",
        "dropTable",
        "dropTableIfExists",
        "addIndex",
        "createIndex",
        "addConstraint",
    ] {
        for (i, _, _) in calls(&text, kw) {
            // `.table(` of Knex only after `schema`
            if kw == "table" {
                let before = text[..i].trim_end();
                if !(before.ends_with('.')
                    && before[..before.len() - 1].trim_end().ends_with("schema"))
                {
                    continue;
                }
            }
            events.push((i, kw));
        }
    }
    events.sort();
    events.dedup_by_key(|e| e.0);
    for (i, kw) in events {
        let open = i + kw.len();
        let Some((args, end)) = balanced(&text, open, b'(', b')') else {
            continue;
        };
        let l = loc(file, &text, i);
        let parts = split_top(&args);
        let first = parts
            .first()
            .map(|x| x.trim().to_string())
            .unwrap_or_default();
        match kw {
            "createTable" | "createTableIfNotExists" | "alterTable" | "table" => {
                let create = kw.starts_with("create");
                // TypeORM: createTable(new Table({ name: 'x', columns: [...] }))
                if first.starts_with("new Table(") {
                    let inner = first.trim_start_matches("new Table(").trim_end_matches(')');
                    let inner = inner.trim().trim_start_matches('{').trim_end_matches('}');
                    let Some(name) = opt(inner, "name").and_then(|x| first_str(&x)) else {
                        continue;
                    };
                    let mut t = Table {
                        name,
                        at: l.clone(),
                        source: "typeorm",
                        ..Table::default()
                    };
                    typeorm_table(&mut t, inner, &l);
                    s.put(t);
                    n += 1;
                    continue;
                }
                let Some(name) = first_str(&first) else {
                    continue;
                };
                if name.contains(' ') {
                    continue;
                }
                let mut t = if create {
                    Table {
                        name: name.clone(),
                        at: l.clone(),
                        source: "knex",
                        ..Table::default()
                    }
                } else {
                    table_of(s, &name, &l, "knex")
                };
                let second = parts
                    .get(1)
                    .map(|x| x.trim().to_string())
                    .unwrap_or_default();
                if let Some((var, body)) = js_fn(&second) {
                    // Knex: the callback's statements
                    let body_at = text[open..end]
                        .find(&body)
                        .map(|x| x + open)
                        .unwrap_or(open);
                    knex_body(&mut t, &var, &body, &text, body_at, file);
                } else if second.starts_with('{') {
                    // Sequelize: createTable('t', { col: {...} })
                    let obj = second.trim_start_matches('{').trim_end_matches('}');
                    for (k, v) in js_object(obj) {
                        let spec = v.trim().trim_start_matches('{').trim_end_matches('}');
                        sequelize_col(&mut t, &k, spec, &l);
                    }
                } else {
                    // Kysely: createTable('t').addColumn(...)...
                    let (cs, _) = chain(&text, end);
                    for (m, a) in cs {
                        match m.as_str() {
                            "addColumn" | "modifyColumn" => kysely_col(&mut t, &a, &l),
                            "dropColumn" => {
                                if let Some(c) = first_str(&a) {
                                    t.cols.retain(|x| x.name != c);
                                }
                            }
                            "renameColumn" => {
                                let ns = strs(&a);
                                if ns.len() == 2 {
                                    if let Some(c) = t.cols.iter_mut().find(|c| c.name == ns[0]) {
                                        c.name = ns[1].clone();
                                    }
                                }
                            }
                            "renameTo" => {
                                if let Some(nn) = first_str(&a) {
                                    t.name = nn;
                                }
                            }
                            "addUniqueConstraint" => {
                                let ps = split_top(&a);
                                if let Some(cs) = ps.get(1) {
                                    t.uniques.push(Uniq {
                                        name: first_str(&ps[0]),
                                        cols: strs(cs),
                                        pred: None,
                                        at: l.clone(),
                                    });
                                }
                            }
                            "addPrimaryKeyConstraint" => {
                                if let Some(cs) = split_top(&a).get(1) {
                                    t.pk = strs(cs);
                                }
                            }
                            "addForeignKeyConstraint" => {
                                let ps = split_top(&a);
                                if let (Some(c), Some(tt)) =
                                    (ps.get(1), ps.get(2).and_then(|x| first_str(x)))
                                {
                                    t.fks.push(Fk {
                                        cols: strs(c),
                                        table: tt.to_lowercase(),
                                        refs: Vec::new(),
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                    if t.cols.is_empty() && create {
                        continue;
                    }
                }
                if t.cols.is_empty() && create {
                    continue;
                }
                if create {
                    s.put(t);
                } else {
                    replace(s, t);
                }
                n += 1;
            }
            "addColumn" => {
                // Sequelize addColumn('t', 'c', {...}); TypeORM addColumn('t', new TableColumn({...}))
                let Some(tn) = first_str(&first) else {
                    continue;
                };
                let Some(t) = s.table_mut(&tn) else { continue };
                if let Some(c) = parts.get(1).map(|x| x.trim().to_string()) {
                    if c.starts_with("new TableColumn(") {
                        let inner = c
                            .trim_start_matches("new TableColumn(")
                            .trim_end_matches(')');
                        typeorm_column(
                            t,
                            inner.trim().trim_start_matches('{').trim_end_matches('}'),
                            &l,
                        );
                    } else if let (Some(cn), Some(spec)) = (first_str(&c), parts.get(2)) {
                        let spec = spec.trim().trim_start_matches('{').trim_end_matches('}');
                        sequelize_col(t, &cn, spec, &l);
                    }
                }
            }
            "removeColumn" | "dropColumn" => {
                let ns = strs(&args);
                if ns.len() >= 2 {
                    if let Some(t) = s.table_mut(&ns[0]) {
                        t.cols.retain(|c| c.name != ns[1]);
                    }
                }
            }
            "renameColumn" => {
                let ns = strs(&args);
                if ns.len() >= 3 {
                    if let Some(t) = s.table_mut(&ns[0]) {
                        if let Some(c) = t.cols.iter_mut().find(|c| c.name == ns[1]) {
                            c.name = ns[2].clone();
                        }
                    }
                }
            }
            "renameTable" => {
                let ns = strs(&args);
                if ns.len() >= 2 {
                    if let Some(t) = s.table_mut(&ns[0]) {
                        t.name = ns[1].clone();
                    }
                }
            }
            "dropTable" | "dropTableIfExists" => {
                if let Some(tn) = first_str(&first) {
                    if !tn.contains(' ') {
                        s.drop_table(&tn);
                    }
                }
            }
            "addIndex" | "addConstraint" => {
                // Sequelize: addIndex('t', ['a', 'b'], { unique: true }) or addIndex('t', { fields, unique })
                let Some(tn) = first_str(&first) else {
                    continue;
                };
                let rest = parts[1..].join(",");
                let unique = truthy(opt(
                    rest.trim().trim_start_matches('{').trim_end_matches('}'),
                    "unique",
                )) || rest.contains("unique: true")
                    || opt(&rest.replace(['{', '}'], ""), "type")
                        .is_some_and(|v| v.contains("unique"));
                if !unique {
                    continue;
                }
                let cols = match parts.get(1).map(|x| x.trim()) {
                    Some(x) if x.starts_with('[') => strs(x.split(']').next().unwrap_or("")),
                    _ => opt(&rest.replace(['{', '}'], ""), "fields")
                        .map(|f| strs(f.split(']').next().unwrap_or("")))
                        .unwrap_or_default(),
                };
                if let Some(t) = s.table_mut(&tn) {
                    if !cols.is_empty() {
                        t.uniques.push(Uniq {
                            name: None,
                            cols,
                            pred: rest.contains("where").then(|| "partial".to_string()),
                            at: l,
                        });
                    }
                }
            }
            "createIndex" => {
                // Kysely: createIndex('n').on('t').columns(['a']).unique()
                let (cs, _) = chain(&text, end);
                if !cs.iter().any(|(m, _)| m == "unique") {
                    continue;
                }
                let tn = cs
                    .iter()
                    .find(|(m, _)| m == "on")
                    .and_then(|(_, a)| first_str(a));
                let cols: Vec<String> = cs
                    .iter()
                    .filter(|(m, _)| m == "columns" || m == "column")
                    .flat_map(|(_, a)| strs(a))
                    .collect();
                let pred = cs
                    .iter()
                    .any(|(m, _)| m == "where")
                    .then(|| "partial".to_string());
                if let Some(t) = tn.and_then(|tn| s.table_mut(&tn)) {
                    if !cols.is_empty() {
                        t.uniques.push(Uniq {
                            name: first_str(&first),
                            cols,
                            pred,
                            at: l,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    n
}

// ---------------------------------------------------------------- TypeORM entities

/// The decorators and the property of each member of a TypeORM entity's class body:
/// (decorators as (name, args), the property's name, its type text, the position).
/// A member of a class: its decorators as (name, args), its name, its type text, and where it
/// starts.
type Member = (Vec<(String, String)>, String, String, usize);

fn ts_members(body: &str) -> Vec<Member> {
    let mut out = Vec::new();
    let mut decos: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    let b = body.as_bytes();
    let mut start = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c == '@' {
            if decos.is_empty() {
                start = i;
            }
            let s0 = i + 1;
            let mut j = s0;
            while j < b.len() && ((b[j] as char).is_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            let name = body[s0..j].to_string();
            let mut args = String::new();
            if b.get(j) == Some(&b'(') {
                if let Some((a, e)) = balanced(body, j, b'(', b')') {
                    args = a;
                    j = e;
                }
            }
            decos.push((name, args));
            i = j;
            continue;
        }
        if !decos.is_empty() && (c.is_alphabetic() || c == '_') {
            // `public name?: Type;` or `name!: Type`
            let line_end = body[i..]
                .find([';', '\n', '='])
                .map(|x| x + i)
                .unwrap_or(b.len());
            let decl = body[i..line_end].trim();
            let decl = decl
                .trim_start_matches("public ")
                .trim_start_matches("private ")
                .trim_start_matches("protected ")
                .trim_start_matches("readonly ")
                .trim();
            if let Some(colon) = decl.find(':') {
                let name = decl[..colon]
                    .trim()
                    .trim_end_matches(['?', '!'])
                    .to_string();
                let ty = decl[colon + 1..].trim().to_string();
                if name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.is_empty() {
                    out.push((std::mem::take(&mut decos), name, ty, start));
                }
            }
            decos.clear();
            i = line_end;
            continue;
        }
        i += 1;
    }
    out
}

/// TypeORM entities of one file: `@Entity('name') class X { @Column(...) prop: T }`.
pub fn typeorm_entities(s: &mut Schema, text: &str, file: &str) -> usize {
    let mut n = 0;
    for (i, args, end) in calls(text, "@Entity") {
        let Some(ci) = text[end..].find("class ").map(|x| x + end) else {
            continue;
        };
        let class: String = text[ci + 6..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let Some(o) = text[ci..].find('{').map(|x| x + ci) else {
            continue;
        };
        let Some((body, _)) = balanced(text, o, b'{', b'}') else {
            continue;
        };
        let name = first_str(&args)
            .filter(|x| !x.is_empty())
            .or_else(|| {
                opt(
                    args.trim().trim_start_matches('{').trim_end_matches('}'),
                    "name",
                )
                .and_then(|v| first_str(&v))
            })
            .unwrap_or_else(|| snake(&class));
        let l = loc(file, text, i);
        let mut t = Table {
            name,
            at: l.clone(),
            source: "typeorm",
            ..Table::default()
        };
        // class-level @Index([...], { unique: true }) and @Unique([...]) before the class
        let head = &text[i..ci];
        for (_, a, _) in calls(head, "@Index").chain(calls(head, "@Unique")) {
            let is_unique = head.contains("@Unique(") || a.contains("unique: true");
            if is_unique && a.contains('[') {
                let inner = a
                    .split('[')
                    .nth(1)
                    .unwrap_or("")
                    .split(']')
                    .next()
                    .unwrap_or("");
                t.uniques.push(Uniq {
                    name: None,
                    cols: strs(inner),
                    pred: opt(&a, "where").and_then(|w| first_str(&w)).or(None),
                    at: l.clone(),
                });
            }
        }
        for (decos, prop, ty, pos) in ts_members(&body) {
            let ml = loc(file, text, o + 1 + pos);
            let get = |d: &str| decos.iter().find(|(n, _)| n == d).map(|(_, a)| a.clone());
            let column = [
                "Column",
                "PrimaryColumn",
                "PrimaryGeneratedColumn",
                "CreateDateColumn",
                "UpdateDateColumn",
                "DeleteDateColumn",
                "VersionColumn",
            ]
            .iter()
            .find_map(|d| get(d).map(|a| (*d, a)));
            if let Some((d, a)) = column {
                let parts = split_top(&a);
                let ty0 = parts
                    .first()
                    .and_then(|x| first_str(x).filter(|_| x.trim().starts_with(['\'', '"'])));
                let obj = parts
                    .iter()
                    .find(|x| x.trim().starts_with('{'))
                    .map(|x| {
                        x.trim()
                            .trim_start_matches('{')
                            .trim_end_matches('}')
                            .to_string()
                    })
                    .unwrap_or_default();
                let cname = opt(&obj, "name")
                    .and_then(|v| first_str(&v))
                    .unwrap_or_else(|| prop.clone());
                let cty = ty0
                    .or_else(|| opt(&obj, "type").and_then(|v| first_str(&v)))
                    .unwrap_or_else(|| match d {
                        "CreateDateColumn" | "UpdateDateColumn" | "DeleteDateColumn" => {
                            "timestamp".into()
                        }
                        "PrimaryGeneratedColumn" => {
                            if a.contains("uuid") {
                                "uuid".into()
                            } else {
                                "int".into()
                            }
                        }
                        _ => ty.trim_end_matches(" | null").trim().to_lowercase(),
                    });
                let mut c = col(
                    &cname,
                    &cty,
                    truthy(opt(&obj, "nullable")) || d == "DeleteDateColumn",
                    opt(&obj, "default").is_some() || d != "Column" && d != "PrimaryColumn",
                    &ml,
                );
                c.array = truthy(opt(&obj, "array"));
                c.quoted = cname.chars().any(|ch| ch.is_uppercase());
                if d.starts_with("Primary") {
                    t.pk.push(cname.clone());
                }
                if truthy(opt(&obj, "unique")) {
                    t.uniques.push(Uniq {
                        name: None,
                        cols: vec![cname.clone()],
                        pred: None,
                        at: ml.clone(),
                    });
                }
                t.put_col(c);
            } else if get("ManyToOne").is_some() || get("OneToOne").is_some() {
                let jc = get("JoinColumn").unwrap_or_default();
                let cname = opt(
                    jc.trim().trim_start_matches('{').trim_end_matches('}'),
                    "name",
                )
                .and_then(|v| first_str(&v))
                .unwrap_or_else(|| format!("{prop}Id"));
                if t.col(&cname).is_none() {
                    let mut c = col(&cname, "int", true, false, &ml);
                    c.quoted = cname.chars().any(|ch| ch.is_uppercase());
                    t.put_col(c);
                }
            }
        }
        if !t.cols.is_empty() {
            s.put(t);
            n += 1;
        }
    }
    n
}

// ---------------------------------------------------------------- Prisma

/// The models of a Prisma schema: `model X { field Type @attr ... @@unique([...]) @@map("x") }`.
pub fn prisma(s: &mut Schema, text: &str, file: &str) -> usize {
    let mut n = 0;
    let mut from = 0;
    let models: Vec<String> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("model "))
        .map(|r| r.split_whitespace().next().unwrap_or("").to_string())
        .collect();
    while let Some(i) = text[from..].find("model ").map(|x| x + from) {
        from = i + 6;
        if i > 0 && !text[..i].ends_with('\n') {
            continue;
        }
        let model: String = text[i + 6..]
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let Some(o) = text[i..].find('{').map(|x| x + i) else {
            break;
        };
        let Some((body, end)) = balanced(text, o, b'{', b'}') else {
            break;
        };
        from = end;
        let base = line_at(text, o);
        let mut t = Table {
            name: model.clone(),
            quoted: true,
            at: loc(file, text, i),
            source: "prisma",
            ..Table::default()
        };
        for (k, l) in body.lines().enumerate() {
            let l = l.split("//").next().unwrap_or("").trim();
            let at = Loc {
                file: file.to_string(),
                line: base + k,
            };
            if let Some(r) = l.strip_prefix("@@map(") {
                if let Some(m) = first_str(r) {
                    t.name = m;
                }
                continue;
            }
            if let Some(r) = l
                .strip_prefix("@@unique(")
                .or_else(|| l.strip_prefix("@@id("))
            {
                let inner = r
                    .split('[')
                    .nth(1)
                    .unwrap_or("")
                    .split(']')
                    .next()
                    .unwrap_or("");
                let cols: Vec<String> = inner
                    .split(',')
                    .map(|x| x.trim().split('(').next().unwrap_or("").trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect();
                if l.starts_with("@@id") {
                    t.pk = cols;
                } else {
                    t.uniques.push(Uniq {
                        name: None,
                        cols,
                        pred: None,
                        at,
                    });
                }
                continue;
            }
            let mut w = l.split_whitespace();
            let (Some(f), Some(ty)) = (w.next(), w.next()) else {
                continue;
            };
            if f.starts_with('@') || !f.chars().all(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let base_ty = ty.trim_end_matches(['?', ']', '[']);
            // a relation field: the column is its `fields: [...]`
            if models.iter().any(|m| m == base_ty) {
                continue;
            }
            let cname = l
                .find("@map(")
                .and_then(|x| first_str(&l[x..]))
                .unwrap_or_else(|| f.to_string());
            let mut c = col(
                &cname,
                base_ty,
                ty.ends_with('?'),
                l.contains("@default("),
                &at,
            );
            c.array = ty.ends_with("[]");
            c.quoted = true;
            if l.contains("@id") {
                t.pk = vec![cname.clone()];
            }
            if l.contains("@unique") {
                t.uniques.push(Uniq {
                    name: None,
                    cols: vec![cname.clone()],
                    pred: None,
                    at: at.clone(),
                });
            }
            t.put_col(c);
        }
        // the columns named by @@unique and @@id are the fields' names: map them to columns
        let rename: Vec<(String, String)> = body
            .lines()
            .filter_map(|l| {
                let l = l.trim();
                let f = l.split_whitespace().next()?;
                let m = l.find("@map(").and_then(|x| first_str(&l[x..]))?;
                Some((f.to_string(), m))
            })
            .collect();
        for u in t.uniques.iter_mut() {
            for c in u.cols.iter_mut() {
                if let Some((_, m)) = rename.iter().find(|(f, _)| f == c) {
                    *c = m.clone();
                }
            }
        }
        // relations: `author User @relation(fields: [authorId], references: [id])`
        for l in body.lines() {
            let l = l.trim();
            let mut w = l.split_whitespace();
            let (Some(_), Some(ty)) = (w.next(), w.next()) else {
                continue;
            };
            let tt = ty.trim_end_matches(['?', ']', '[']);
            if let (true, Some(r)) = (models.iter().any(|m| m == tt), l.find("fields:")) {
                let inner = l[r..]
                    .split('[')
                    .nth(1)
                    .unwrap_or("")
                    .split(']')
                    .next()
                    .unwrap_or("");
                let cols: Vec<String> = inner
                    .split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect();
                if !cols.is_empty() {
                    t.fks.push(Fk {
                        cols: cols
                            .iter()
                            .map(|c| {
                                rename
                                    .iter()
                                    .find(|(f, _)| f == c)
                                    .map(|x| x.1.clone())
                                    .unwrap_or(c.clone())
                            })
                            .collect(),
                        table: tt.to_lowercase(),
                        refs: Vec::new(),
                    });
                }
            }
        }
        if !t.cols.is_empty() {
            s.put(t);
            n += 1;
        }
    }
    n
}

// ---------------------------------------------------------------- Drizzle

/// Drizzle's tables of one file: `export const x = pgTable('name', { key: integer('col')... })`
/// (also `mysqlTable`, `sqliteTable`).
pub fn drizzle(s: &mut Schema, text: &str, file: &str) -> usize {
    let mut n = 0;
    let mut vars: Vec<(String, String)> = Vec::new();
    for kw in ["pgTable", "mysqlTable", "sqliteTable"] {
        for (i, args, _) in calls(text, kw) {
            let parts = split_top(&args);
            let Some(name) = parts.first().and_then(|x| first_str(x)) else {
                continue;
            };
            let var = text[..i]
                .rfind("const ")
                .map(|c| {
                    text[c + 6..i]
                        .split('=')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string()
                })
                .unwrap_or_default();
            let Some(cols) = parts.get(1) else { continue };
            let cols = cols.trim();
            // `(t) => ({...})` builds the columns with a callback
            let obj = match cols.find('{') {
                Some(o) => balanced(cols, o, b'{', b'}')
                    .map(|x| x.0)
                    .unwrap_or_default(),
                None => continue,
            };
            let l = loc(file, text, i);
            let mut t = Table {
                name: name.clone(),
                at: l.clone(),
                source: "drizzle",
                ..Table::default()
            };
            let mut keys: Vec<(String, String)> = Vec::new();
            for (k, v) in js_object(&obj) {
                let v = v.trim().trim_start_matches("t.");
                let fname: String = v
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if fname.is_empty() || v.as_bytes().get(fname.len()) != Some(&b'(') {
                    continue;
                }
                let Some((a, e)) = balanced(v, fname.len(), b'(', b')') else {
                    continue;
                };
                let cname = first_str(&a)
                    .filter(|_| a.trim().starts_with(['\'', '"']))
                    .unwrap_or_else(|| snake(&k));
                let (cs, _) = chain(v, e);
                let has = |m: &str| cs.iter().any(|(x, _)| x == m);
                let mode = opt(
                    a.split_once(',')
                        .map(|x| x.1)
                        .unwrap_or("")
                        .trim()
                        .trim_start_matches('{')
                        .trim_end_matches('}'),
                    "mode",
                )
                .and_then(|m| first_str(&m))
                .unwrap_or_default();
                let ty = match (fname.as_str(), mode.as_str()) {
                    (_, "boolean") => "boolean".to_string(),
                    (_, "timestamp" | "timestamp_ms" | "date") => "timestamp".to_string(),
                    (f, _) => f.to_lowercase(),
                };
                let mut c = col(
                    &cname,
                    &ty,
                    !has("notNull") && !has("primaryKey"),
                    cs.iter()
                        .any(|(x, _)| x.starts_with("default") || x.starts_with("$default"))
                        || ty.contains("serial"),
                    &l,
                );
                c.array = has("array");
                c.quoted = cname.chars().any(|ch| ch.is_uppercase());
                if has("primaryKey") {
                    t.pk = vec![cname.clone()];
                }
                if has("unique") {
                    t.uniques.push(Uniq {
                        name: None,
                        cols: vec![cname.clone()],
                        pred: None,
                        at: l.clone(),
                    });
                }
                if let Some((_, r)) = cs.iter().find(|(x, _)| x == "references") {
                    // `() => users.id`
                    if let Some(target) = r
                        .split("=>")
                        .nth(1)
                        .and_then(|x| x.trim().split('.').next())
                    {
                        t.fks.push(Fk {
                            cols: vec![cname.clone()],
                            table: format!("hydo-var:{}", target.trim()),
                            refs: Vec::new(),
                        });
                    }
                }
                keys.push((k.clone(), cname));
                t.put_col(c);
            }
            // the third argument: uniqueIndex('n').on(t.a, t.b), unique().on(...)
            if let Some(extra) = parts.get(2) {
                let mut from = 0;
                while let Some(u) = extra[from..].find("unique").map(|x| x + from) {
                    let Some(on) = extra[u..].find(".on(").map(|x| x + u) else {
                        break;
                    };
                    let Some((a, e)) = balanced(extra, on + 3, b'(', b')') else {
                        break;
                    };
                    from = e;
                    let cols: Vec<String> = a
                        .split(',')
                        .filter_map(|x| x.trim().rsplit('.').next().map(|k| k.to_string()))
                        .map(|k| {
                            keys.iter()
                                .find(|(kk, _)| *kk == k)
                                .map(|x| x.1.clone())
                                .unwrap_or(k)
                        })
                        .collect();
                    let pred = extra[e..]
                        .trim_start()
                        .starts_with(".where(")
                        .then(|| "partial".to_string());
                    t.uniques.push(Uniq {
                        name: None,
                        cols,
                        pred,
                        at: l.clone(),
                    });
                }
            }
            if !var.is_empty() {
                vars.push((var, name.clone()));
            }
            if !t.cols.is_empty() {
                s.put(t);
                n += 1;
            }
        }
    }
    // references by variable: the table of that variable, when this file declares it
    for t in s.tables.iter_mut() {
        for f in t.fks.iter_mut() {
            if let Some(v) = f.table.strip_prefix("hydo-var:") {
                f.table = vars
                    .iter()
                    .find(|(x, _)| x == v)
                    .map(|x| x.1.to_lowercase())
                    .unwrap_or_else(|| v.to_lowercase());
            }
        }
    }
    n
}

// ---------------------------------------------------------------- Go structs with GORM or xorm tags

/// The value of `key` in a Go struct tag (`gorm:"column:x;not null"`).
fn go_tag(tags: &str, key: &str) -> Option<String> {
    let pat = format!("{key}:\"");
    let i = tags.find(&pat)?;
    let r = &tags[i + pat.len()..];
    Some(r[..r.find('"')?].to_string())
}

/// Go structs whose fields have GORM or xorm tags (or that embed `gorm.Model`): a table each,
/// named by its `TableName()` method, else by the struct's name (GORM: snake case, plural;
/// xorm: snake case).
pub fn go_structs(s: &mut Schema, text: &str, file: &str) -> usize {
    let mut n = 0;
    let mut from = 0;
    while let Some(i) = text[from..].find("type ").map(|x| x + from) {
        from = i + 5;
        let rest = &text[i + 5..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let after = rest[name.len()..].trim_start();
        if name.is_empty() || !after.starts_with("struct") {
            continue;
        }
        let Some(o) = text[i..].find('{').map(|x| x + i) else {
            break;
        };
        let Some((body, end)) = balanced(text, o, b'{', b'}') else {
            break;
        };
        from = end;
        let gorm = body.contains("gorm:\"") || body.contains("gorm.Model");
        let xorm = body.contains("xorm:\"");
        if !gorm && !xorm {
            continue;
        }
        // `func (X) TableName() string { return "x" }`
        let tn = [
            format!("({name}) TableName()"),
            format!("*{name}) TableName()"),
        ]
        .iter()
        .find_map(|p| {
            let k = text.find(p.as_str())?;
            let r = &text[k..];
            let ret = r.find("return")?;
            first_str(&r[ret..r[ret..].find('\n').map(|x| x + ret).unwrap_or(r.len())])
        })
        .unwrap_or_else(|| {
            if gorm {
                plural(&snake(&name))
            } else {
                snake(&name)
            }
        });
        let base = line_at(text, o);
        let mut t = Table {
            name: tn,
            at: loc(file, text, i),
            source: if gorm { "gorm" } else { "xorm" },
            ..Table::default()
        };
        let mut groups: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for (k, l) in body.lines().enumerate() {
            let l = l.split("//").next().unwrap_or("").trim();
            let at = Loc {
                file: file.to_string(),
                line: base + k,
            };
            if l == "gorm.Model" {
                t.put_col(col("id", "bigint", false, true, &at));
                t.pk = vec!["id".into()];
                for c in ["created_at", "updated_at"] {
                    t.put_col(col(c, "timestamp", true, false, &at));
                }
                t.put_col(col("deleted_at", "timestamp", true, false, &at));
                continue;
            }
            let tags = l.find('`').map(|x| &l[x..]).unwrap_or("");
            let decl = l.split('`').next().unwrap_or("").trim();
            let mut w = decl.split_whitespace();
            let (Some(f), Some(ty)) = (w.next(), w.next()) else {
                continue;
            };
            if !f.chars().next().is_some_and(|c| c.is_uppercase()) {
                continue;
            }
            let g = go_tag(tags, "gorm").unwrap_or_default();
            let x = go_tag(tags, "xorm").unwrap_or_default();
            if g == "-" || x == "-" || x.contains("extends") {
                continue;
            }
            let gparts: Vec<&str> = g.split(';').map(str::trim).collect();
            let gget = |k: &str| {
                gparts
                    .iter()
                    .find_map(|p| p.strip_prefix(&format!("{k}:")).map(str::to_string))
            };
            let xl = x.to_lowercase();
            let xq = x.split('\'').nth(1).map(str::to_string);
            let cname = gget("column").or(xq).unwrap_or_else(|| snake(f));
            let tyl = ty.to_lowercase();
            // a field of another struct or a list of them is a relation, not a column
            let scalar = [
                "int",
                "uint",
                "string",
                "bool",
                "float",
                "time.time",
                "[]byte",
                "decimal",
                "uuid",
                "json",
                "sql.null",
                "gorm.deletedat",
                "timeutil",
                "byte",
            ]
            .iter()
            .any(|k| tyl.contains(k));
            if !scalar || tyl.starts_with("[]") && !tyl.starts_with("[]byte") {
                continue;
            }
            let pk = gparts.iter().any(|p| {
                p.eq_ignore_ascii_case("primaryKey") || p.eq_ignore_ascii_case("primary_key")
            }) || xl.split_whitespace().any(|w| w == "pk")
                || (gorm && f == "ID");
            let ctype = if tyl.contains("deletedat") || tyl.contains("time") {
                "timestamp".to_string()
            } else {
                tyl.trim_start_matches('*')
                    .trim_start_matches("sql.null")
                    .to_string()
            };
            let notnull = gparts.iter().any(|p| p.eq_ignore_ascii_case("not null"))
                || xl.contains("notnull")
                || xl.contains("not null");
            let mut c = col(
                &cname,
                &ctype,
                ty.starts_with('*')
                    || tyl.contains("sql.null")
                    || tyl.contains("deletedat")
                    || !notnull && !tyl.contains("int") && !tyl.contains("bool") && !pk,
                gget("default").is_some()
                    || xl.contains("default")
                    || xl.contains("autoincr")
                    || pk,
                &at,
            );
            c.unsigned = tyl.trim_start_matches('*').starts_with("uint");
            if pk {
                t.pk.push(cname.clone());
            }
            if gparts.iter().any(|p| p.eq_ignore_ascii_case("unique"))
                || xl.split_whitespace().any(|w| w == "unique")
            {
                t.uniques.push(Uniq {
                    name: None,
                    cols: vec![cname.clone()],
                    pred: None,
                    at: at.clone(),
                });
            }
            // a composite unique key: gorm `uniqueIndex:name`, xorm `unique(name)`
            if let Some(u) = gget("uniqueIndex") {
                groups
                    .entry(u.split(',').next().unwrap_or("").to_string())
                    .or_default()
                    .push(cname.clone());
            }
            if let Some(k) = xl.find("unique(") {
                let g0 = xl[k + 7..].split(')').next().unwrap_or("").to_string();
                groups.entry(g0).or_default().push(cname.clone());
            }
            t.put_col(c);
        }
        for (_, cols) in groups {
            if !cols.is_empty() {
                t.uniques.push(Uniq {
                    name: None,
                    cols,
                    pred: None,
                    at: t.at.clone(),
                });
            }
        }
        if !t.cols.is_empty() {
            s.put(t);
            n += 1;
        }
    }
    n
}

// ---------------------------------------------------------------- Ecto

/// Ecto's `:name` or `"name"`.
fn ex_name(x: &str) -> Option<String> {
    rb_name(x)
}

/// An Ecto type: `:string`, `{:array, :integer}`, `references(:users)`.
fn ex_type(x: &str) -> (String, bool) {
    let x = x.trim();
    if let Some(r) = x.strip_prefix("{:array,") {
        return (
            r.trim()
                .trim_end_matches('}')
                .trim()
                .trim_start_matches(':')
                .to_string(),
            true,
        );
    }
    if x.starts_with("references(") {
        return ("bigint".into(), false);
    }
    let t = x.trim_start_matches(':').to_string();
    let t = match t.as_str() {
        "utc_datetime" | "naive_datetime" | "utc_datetime_usec" | "naive_datetime_usec" => {
            "timestamp".into()
        }
        "map" => "jsonb".into(),
        "binary_id" => "uuid".into(),
        "id" => "bigint".into(),
        _ => t,
    };
    (t, false)
}

/// Ecto migrations: `create table(:t) do add ... end`, `alter table(:t) do ... end`,
/// `create unique_index(:t, [:a, :b], where: "...")`, `rename table(...)`, `drop table(:t)`.
pub fn ecto(s: &mut Schema, text: &str, file: &str) -> usize {
    let text = if text.contains("def down") {
        up_part(text)
    } else {
        text.to_string()
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut n = 0;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i].trim();
        let at = Loc {
            file: file.to_string(),
            line: i + 1,
        };
        let create = l.starts_with("create table(") || l.starts_with("create_if_not_exists table(");
        let alter = l.starts_with("alter table(");
        if (create || alter) && l.ends_with(" do") {
            let open = l.find("table(").unwrap_or(0) + 5;
            let Some((args, _)) = balanced(l, open, b'(', b')') else {
                i += 1;
                continue;
            };
            let parts = split_top(&args);
            let Some(name) = parts.first().and_then(|x| ex_name(x)) else {
                i += 1;
                continue;
            };
            let mut t = if create {
                let mut t = Table {
                    name: name.clone(),
                    at: at.clone(),
                    source: "ecto",
                    ..Table::default()
                };
                if !args.contains("primary_key: false") {
                    t.put_col(col("id", "bigint", false, true, &at));
                    t.pk = vec!["id".into()];
                }
                t
            } else {
                table_of(s, &name, &at, "ecto")
            };
            i += 1;
            while i < lines.len() && lines[i].trim() != "end" {
                let x = lines[i].trim();
                let la = Loc {
                    file: file.to_string(),
                    line: i + 1,
                };
                if x.starts_with("timestamps") {
                    for c in ["inserted_at", "updated_at"] {
                        t.put_col(col(c, "timestamp", false, false, &la));
                    }
                } else if let Some(r) = x
                    .strip_prefix("add ")
                    .or_else(|| x.strip_prefix("modify "))
                    .or_else(|| x.strip_prefix("add_if_not_exists "))
                {
                    let ps = split_top(r);
                    if let (Some(cn), Some(ty)) = (ps.first().and_then(|p| ex_name(p)), ps.get(1)) {
                        let (cty, array) = ex_type(ty);
                        let opts: Vec<String> = ps[2..].to_vec();
                        let mut c = col(
                            &cn,
                            &cty,
                            rb_opt(&opts, "null").as_deref() != Some("false")
                                && !truthy(rb_opt(&opts, "primary_key")),
                            rb_opt(&opts, "default").is_some(),
                            &la,
                        );
                        c.array = array;
                        if truthy(rb_opt(&opts, "primary_key")) {
                            t.pk = vec![cn.clone()];
                        }
                        if ty.trim().starts_with("references(") {
                            if let Some(tt) =
                                ty.trim().strip_prefix("references(").and_then(ex_name)
                            {
                                t.fks.push(Fk {
                                    cols: vec![cn.clone()],
                                    table: tt,
                                    refs: Vec::new(),
                                });
                            }
                        }
                        t.put_col(c);
                    }
                } else if let Some(r) = x
                    .strip_prefix("remove ")
                    .or_else(|| x.strip_prefix("remove_if_exists "))
                {
                    if let Some(cn) = split_top(r).first().and_then(|p| ex_name(p)) {
                        t.cols.retain(|c| c.name != cn);
                    }
                }
                i += 1;
            }
            if create {
                s.put(t);
            } else {
                replace(s, t);
            }
            n += 1;
            i += 1;
            continue;
        }
        if let Some(r) = l
            .strip_prefix("create unique_index(")
            .or_else(|| l.strip_prefix("create_if_not_exists unique_index("))
        {
            let inner = r.trim_end_matches(')');
            let ps = split_top(inner);
            if let (Some(tn), Some(cs)) = (ps.first().and_then(|p| ex_name(p)), ps.get(1)) {
                let cols = rb_names(cs);
                let pred = rb_opt(&ps[2..], "where").and_then(|w| first_str(&w));
                if let Some(t) = s.table_mut(&tn) {
                    t.uniques.push(Uniq {
                        name: None,
                        cols,
                        pred,
                        at,
                    });
                }
            }
        } else if let Some(r) = l.strip_prefix("rename table(") {
            // rename table(:a), to: table(:b) | rename table(:t), :a, to: :b
            let ps = split_top(r);
            let tn = ps.first().and_then(|p| ex_name(p.trim_end_matches(')')));
            match (tn, ps.get(1).map(|x| x.trim()), ps.get(2)) {
                (Some(a), Some(x), _) if x.starts_with("to: table(") => {
                    if let (Some(t), Some(b)) = (
                        s.table_mut(&a),
                        ex_name(x.trim_start_matches("to: table(").trim_end_matches(')')),
                    ) {
                        t.name = b;
                    }
                }
                (Some(a), Some(c), Some(to)) => {
                    if let (Some(t), Some(c0), Some(b)) = (
                        s.table_mut(&a),
                        ex_name(c),
                        ex_name(to.trim().trim_start_matches("to:")),
                    ) {
                        if let Some(col_) = t.cols.iter_mut().find(|x| x.name == c0) {
                            col_.name = b;
                        }
                    }
                }
                _ => {}
            }
        } else if let Some(r) = l
            .strip_prefix("drop table(")
            .or_else(|| l.strip_prefix("drop_if_exists table("))
        {
            if let Some(tn) = ex_name(r) {
                s.drop_table(&tn);
            }
        }
        i += 1;
    }
    n
}

// ---------------------------------------------------------------- Doctrine entities

/// Doctrine ORM entities of one PHP file, with attributes (`#[ORM\Column(name: 'x')]`) or
/// annotations (`@ORM\Column(name="x")`).
pub fn doctrine(s: &mut Schema, text: &str, file: &str) -> usize {
    if !text.contains("ORM\\Entity") {
        return 0;
    }
    let Some(ci) = text
        .find("\nclass ")
        .or_else(|| text.find("\nfinal class "))
        .or_else(|| text.find("\nabstract class "))
    else {
        return 0;
    };
    let head = &text[..ci];
    let class: String = text[ci..]
        .trim_start()
        .trim_start_matches("final ")
        .trim_start_matches("abstract ")
        .trim_start_matches("class ")
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    let norm = |a: &str| a.replace('=', ":").replace('{', "[").replace('}', "]");
    let tname = head
        .rfind("ORM\\Table(")
        .and_then(|k| balanced(head, k + 9, b'(', b')'))
        .and_then(|(a, _)| opt(&norm(&a), "name"))
        .and_then(|v| first_str(&v))
        .unwrap_or_else(|| snake(&class));
    let mut t = Table {
        name: tname,
        at: loc(file, text, ci + 1),
        source: "doctrine",
        ..Table::default()
    };
    for (_, a, _) in calls(head, "ORM\\UniqueConstraint") {
        if let Some(cs) = opt(&norm(&a), "columns") {
            t.uniques.push(Uniq {
                name: None,
                cols: strs(&cs),
                pred: None,
                at: t.at.clone(),
            });
        }
    }
    // each property with the attributes and annotations before it
    let body = &text[ci..];
    let mut pending = String::new();
    let mut pend_at = 0;
    for (k, line) in body.lines().enumerate() {
        let l = line.trim();
        if l.contains("ORM\\") {
            if pending.is_empty() {
                pend_at = k;
            }
            pending.push_str(l);
            pending.push('\n');
            continue;
        }
        let prop = ["private ", "protected ", "public "]
            .iter()
            .any(|p| l.starts_with(p))
            && l.contains('$')
            && !l.contains("function ");
        if !prop {
            if !(l.starts_with('*') || l.starts_with("/**") || l.starts_with("#[") || l.is_empty())
            {
                pending.clear();
            }
            continue;
        }
        let var: String = l[l.find('$').unwrap_or(0) + 1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let at = Loc {
            file: file.to_string(),
            line: line_at(text, ci) + pend_at,
        };
        let d = std::mem::take(&mut pending);
        let attr = |name: &str| -> Option<String> {
            let k = d.find(&format!("ORM\\{name}"))?;
            let r = &d[k + 4 + name.len()..];
            if r.starts_with('(') {
                balanced(r, 0, b'(', b')').map(|x| norm(&x.0))
            } else {
                Some(String::new())
            }
        };
        if let Some(a) = attr("Column") {
            let cname = opt(&a, "name")
                .and_then(|v| first_str(&v))
                .unwrap_or_else(|| snake(&var));
            let ty = opt(&a, "type")
                .map(|v| {
                    first_str(&v)
                        .unwrap_or_else(|| v.rsplit("::").next().unwrap_or("").to_lowercase())
                })
                .unwrap_or_else(|| "string".into());
            let options = opt(&a, "options").unwrap_or_default();
            let mut c = col(
                &cname,
                &ty,
                truthy(opt(&a, "nullable")),
                options.contains("default") || d.contains("GeneratedValue"),
                &at,
            );
            c.unsigned = options.contains("unsigned") && options.contains("true");
            if d.contains("ORM\\Id") {
                t.pk.push(cname.clone());
            }
            if truthy(opt(&a, "unique")) {
                t.uniques.push(Uniq {
                    name: None,
                    cols: vec![cname.clone()],
                    pred: None,
                    at: at.clone(),
                });
            }
            t.put_col(c);
        } else if attr("ManyToOne").is_some() || attr("OneToOne").is_some() {
            let jc = attr("JoinColumn").unwrap_or_default();
            let cname = opt(&jc, "name")
                .and_then(|v| first_str(&v))
                .unwrap_or_else(|| format!("{}_id", snake(&var)));
            let mut c = col(
                &cname,
                "int",
                opt(&jc, "nullable").is_none_or(|v| v.trim() != "false"),
                false,
                &at,
            );
            c.unsigned = false;
            t.put_col(c);
        }
    }
    if t.cols.is_empty() {
        return 0;
    }
    s.put(t);
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codeigniter_dbforge() {
        let mut s = Schema::default();
        let t = "<?php\nclass Migration_A extends CI_Migration {\n public function up(): void {\n  $this->dbforge->add_field([\n   'id' => ['type' => 'BIGINT', 'unsigned' => true, 'auto_increment' => true],\n   'start_datetime' => ['type' => 'DATETIME', 'null' => true],\n   'is_unavailable' => ['type' => 'TINYINT', 'default' => '0'],\n  ]);\n  $this->dbforge->add_key('id', true);\n  $this->dbforge->create_table('appointments', true, ['engine' => 'InnoDB']);\n  $fields = ['is_unavailable' => ['name' => 'is_unavailability', 'type' => 'TINYINT']];\n  $this->dbforge->modify_column('appointments', $fields);\n }\n public function down(): void { $this->dbforge->drop_table('appointments'); }\n}\n";
        assert_eq!(codeigniter(&mut s, t, "m/001.php"), 2);
        let a = s.table("appointments").expect("the table");
        assert!(a.prefixed);
        assert_eq!(a.pk, vec!["id".to_string()]);
        assert!(a.col("is_unavailability").is_some() && a.col("is_unavailable").is_none());
        assert!(a.col("start_datetime").unwrap().nullable);
    }

    #[test]
    fn rails_schema_and_migrations() {
        let mut s = Schema::default();
        let t = "ActiveRecord::Schema[7.1].define(version: 1) do\n  create_table \"polls\", force: :cascade do |t|\n    t.bigint \"account_id\"\n    t.boolean \"multiple\", default: false, null: false\n    t.bigint \"cached_tallies\", default: [], null: false, array: true\n    t.datetime \"expires_at\"\n    t.index [\"account_id\", \"status_id\"], name: \"x\", unique: true, where: \"(deleted_at IS NULL)\"\n    t.timestamps\n  end\n  add_foreign_key \"polls\", \"accounts\"\nend\n";
        assert_eq!(rails(&mut s, t, "db/schema.rb"), 1);
        let p = s.table("polls").unwrap();
        assert_eq!(p.pk, vec!["id".to_string()]);
        assert!(p.col("cached_tallies").unwrap().array);
        assert!(!p.col("multiple").unwrap().nullable);
        assert_eq!(p.uniques[0].pred.as_deref(), Some("(deleted_at IS NULL)"));
        assert_eq!(p.fks[0].cols, vec!["account_id".to_string()]);
        rails(&mut s, "class A < ActiveRecord::Migration[7.1]\n  def change\n    add_column :polls, :votes_count, :integer, default: 0, null: false\n    rename_column :polls, :expires_at, :ends_at\n  end\nend\n", "db/migrate/2_a.rb");
        let p = s.table("polls").unwrap();
        assert!(p.col("votes_count").is_some() && p.col("ends_at").is_some());
        // a model's enum names the codes of the rows that no longer count
        let mut s = Schema::default();
        rails_enums(&mut s, "class Booking < ApplicationRecord\n  enum :status, { pending: 0, confirmed: 1, canceled: 2 }\nend\n");
        rails(
            &mut s,
            "create_table \"bookings\" do |t|\n  t.integer \"status\", default: 0\nend\n",
            "db/schema.rb",
        );
        s.settle();
        assert_eq!(
            s.table("bookings").unwrap().col("status").unwrap().dead,
            vec!["2".to_string()]
        );
    }

    #[test]
    fn knex_kysely_sequelize_typeorm_migrations() {
        let mut s = Schema::default();
        let knex = "exports.up = function (knex) {\n  return knex.schema.createTable('links', (table) => {\n    table.increments('id').primary();\n    table.integer('visit_count').notNullable().defaultTo(0);\n    table.integer('max_visits').unsigned();\n    table.integer('user_id').references('id').inTable('users');\n    table.unique(['user_id', 'address']);\n  });\n};\nexports.down = function (knex) { return knex.schema.dropTable('links'); };\n";
        js_migrations(&mut s, knex, "migrations/1.js");
        let l = s.table("links").expect("knex");
        assert_eq!(l.pk, vec!["id".to_string()]);
        assert!(!l.col("visit_count").unwrap().nullable);
        assert_eq!(l.fks[0].table, "users");
        let kysely = "export async function up(db: Kysely<any>): Promise<void> {\n  await db.schema\n    .createTable('pages')\n    .addColumn('id', 'uuid', (col) => col.primaryKey().defaultTo(sql`gen_uuid_v7()`))\n    .addColumn('space_id', 'uuid', (col) => col.references('spaces.id').notNull())\n    .addColumn('tags', sql`integer[]`)\n    .execute();\n  await db.schema.createIndex('u').on('pages').columns(['space_id', 'slug']).unique().execute();\n}\n";
        js_migrations(&mut s, kysely, "migrations/2.ts");
        let p = s.table("pages").expect("kysely");
        assert_eq!(p.pk, vec!["id".to_string()]);
        assert!(p.col("tags").unwrap().array);
        assert_eq!(p.fks[0].table, "spaces");
        let seq = "module.exports = {\n  up: async (queryInterface, Sequelize) => {\n    await queryInterface.createTable('shares', {\n      id: { type: Sequelize.UUID, allowNull: false, primaryKey: true },\n      userId: { type: Sequelize.UUID, allowNull: false, references: { model: 'users', key: 'id' } },\n      views: { type: Sequelize.INTEGER, defaultValue: 0 },\n    });\n    await queryInterface.addIndex('shares', ['userId', 'documentId'], { unique: true });\n  },\n  down: async (queryInterface) => { await queryInterface.dropTable('shares'); },\n};\n";
        js_migrations(&mut s, seq, "migrations/3.js");
        let sh = s.table("shares").expect("sequelize");
        assert!(sh.col("userId").unwrap().quoted && !sh.col("userId").unwrap().nullable);
        assert_eq!(sh.fks[0].table, "users");
        assert_eq!(
            sh.uniques[0].cols,
            vec!["userId".to_string(), "documentId".to_string()]
        );
        let typeorm = "export class A implements MigrationInterface {\n  public async up(queryRunner: QueryRunner): Promise<void> {\n    await queryRunner.createTable(new Table({ name: 'seat', columns: [ { name: 'id', type: 'int', isPrimary: true, isGenerated: true }, { name: 'capacity', type: 'int', isNullable: false } ] }));\n  }\n}\n";
        js_migrations(&mut s, typeorm, "migrations/4.ts");
        assert_eq!(s.table("seat").expect("typeorm").pk, vec!["id".to_string()]);
    }

    #[test]
    fn entities_prisma_drizzle() {
        let mut s = Schema::default();
        let e = "@Entity('poll')\n@Index(['userId', 'noteId'], { unique: true })\nexport class Poll {\n  @PrimaryColumn('varchar', { length: 32 })\n  public noteId: string;\n\n  @Column('integer', { array: true })\n  public votes: number[];\n\n  @Column('boolean')\n  public multiple: boolean;\n\n  @ManyToOne(() => User)\n  @JoinColumn()\n  public user: User | null;\n}\n";
        assert_eq!(typeorm_entities(&mut s, e, "src/poll.ts"), 1);
        let p = s.table("poll").unwrap();
        assert_eq!(p.pk, vec!["noteId".to_string()]);
        assert!(p.col("votes").unwrap().array && p.col("userId").is_some());
        let pr = "model Event {\n  id        Int      @id @default(autoincrement())\n  capacity  Int\n  seatsLeft Int      @map(\"seats_left\")\n  owner     User     @relation(fields: [ownerId], references: [id])\n  ownerId   Int      @map(\"owner_id\")\n  tags      String[]\n  @@unique([ownerId, capacity])\n  @@map(\"events\")\n}\nmodel User {\n  id Int @id\n}\n";
        assert_eq!(prisma(&mut s, pr, "prisma/schema.prisma"), 2);
        let ev = s.table("events").unwrap();
        assert!(ev.col("seats_left").is_some() && ev.col("tags").unwrap().array);
        assert_eq!(ev.fks[0].cols, vec!["owner_id".to_string()]);
        assert_eq!(
            ev.uniques[0].cols,
            vec!["owner_id".to_string(), "capacity".to_string()]
        );
        let dz = "export const users = pgTable('users', { id: serial('id').primaryKey() });\nexport const files = pgTable('files', {\n  id: serial('id').primaryKey(),\n  size: integer('size').notNull(),\n  userId: integer('user_id').references(() => users.id),\n  done: integer('done', { mode: 'boolean' }),\n}, (t) => [uniqueIndex('u').on(t.userId, t.size)]);\n";
        assert_eq!(drizzle(&mut s, dz, "src/schema.ts"), 2);
        let f = s.table("files").unwrap();
        assert_eq!(f.fks[0].table, "users");
        assert_eq!(f.col("done").unwrap().ty, "boolean");
        assert_eq!(
            f.uniques[0].cols,
            vec!["user_id".to_string(), "size".to_string()]
        );
    }

    #[test]
    fn go_ecto_doctrine() {
        let mut s = Schema::default();
        let g = "package model\n\ntype Message struct {\n\tID            uint `gorm:\"primaryKey;autoIncrement\"`\n\tApplicationID uint\n\tTitle         string `gorm:\"type:text\"`\n\tExtras        []byte\n\tDate          time.Time\n}\n\ntype Repo struct {\n\tID      int64  `xorm:\"pk autoincr\"`\n\tOwnerID int64  `xorm:\"UNIQUE(s) index\"`\n\tName    string `xorm:\"UNIQUE(s) NOT NULL\"`\n\tNumStars int `xorm:\"NOT NULL DEFAULT 0\"`\n}\n\nfunc (Repo) TableName() string {\n\treturn \"repository\"\n}\n";
        assert_eq!(go_structs(&mut s, g, "model/m.go"), 2);
        let m = s.table("messages").unwrap();
        assert_eq!(m.pk, vec!["id".to_string()]);
        assert!(m.col("application_id").unwrap().unsigned);
        let r = s.table("repository").unwrap();
        assert_eq!(
            r.uniques[0].cols,
            vec!["owner_id".to_string(), "name".to_string()]
        );
        let ex = "defmodule M do\n  use Ecto.Migration\n  def change do\n    create table(:goals) do\n      add :site_id, references(:sites), null: false\n      add :visitors, :integer, default: 0\n      add :tags, {:array, :string}\n      timestamps()\n    end\n    create unique_index(:goals, [:site_id, :event_name], where: \"event_name IS NOT NULL\")\n  end\nend\n";
        assert_eq!(ecto(&mut s, ex, "priv/repo/migrations/1_a.exs"), 1);
        let go = s.table("goals").unwrap();
        assert!(go.col("tags").unwrap().array && !go.col("site_id").unwrap().nullable);
        assert_eq!(
            go.uniques[0].pred.as_deref(),
            Some("event_name IS NOT NULL")
        );
        let d = "<?php\nnamespace App\\Entity;\nuse Doctrine\\ORM\\Mapping as ORM;\n#[ORM\\Entity]\n#[ORM\\Table(name: 'kimai2_timesheet')]\n#[ORM\\UniqueConstraint(columns: ['user', 'start_time'])]\nclass Timesheet\n{\n    #[ORM\\Id]\n    #[ORM\\GeneratedValue]\n    #[ORM\\Column(name: 'id', type: 'integer')]\n    private ?int $id = null;\n    #[ORM\\Column(name: 'end_time', type: 'datetime', nullable: true)]\n    private ?\\DateTime $end = null;\n    #[ORM\\ManyToOne(targetEntity: User::class)]\n    #[ORM\\JoinColumn(name: 'user', nullable: false)]\n    private ?User $user = null;\n}\n";
        assert_eq!(doctrine(&mut s, d, "src/Entity/Timesheet.php"), 1);
        let ts = s.table("kimai2_timesheet").unwrap();
        assert_eq!(ts.pk, vec!["id".to_string()]);
        assert!(ts.col("end_time").unwrap().nullable && !ts.col("user").unwrap().nullable);
        assert_eq!(
            ts.uniques[0].cols,
            vec!["user".to_string(), "start_time".to_string()]
        );
    }
}
