//! The schema model of promise mining (docs/design/promise-mining.md) and its SQL front end: the
//! tables, columns, keys and constraints that a repository declares, read from `CREATE TABLE`,
//! `ALTER TABLE`, `CREATE INDEX`, `DROP` and `RENAME` statements wherever they are: in `.sql`
//! files and inside the strings of migration code in any language. The ORM front ends
//! (`orm.rs`) fill the same model.

/// Where a declaration is: the file (relative to the repository) and the line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loc {
    pub file: String,
    pub line: usize,
}

impl Loc {
    pub fn show(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

/// One column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Col {
    /// The name as the database keeps it (quoted names keep their case).
    pub name: String,
    /// The name was quoted in the declaration (PostgreSQL keeps its case then).
    pub quoted: bool,
    /// The declared type, lower case, without its arguments (`int`, `varchar`, `boolean`).
    pub ty: String,
    pub nullable: bool,
    pub has_default: bool,
    /// MySQL's `UNSIGNED`, or a type that holds no negative value (Django's `PositiveIntegerField`).
    pub unsigned: bool,
    /// A `CHECK` on this column alone, as written.
    pub check: Option<String>,
    pub at: Loc,
    /// An array of the type (PostgreSQL's `integer[]`, `integer ARRAY`, Prisma's `Int[]`).
    pub array: bool,
    /// The stored values that mark a row that no longer counts, from the code's names for the
    /// column's values (Django's `STATUS_CANCELED = "c"` beside `status = CharField(choices=...)`).
    pub dead: Vec<String>,
}

/// A unique key: its columns, and the predicate of a partial index (`WHERE ...`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uniq {
    pub name: Option<String>,
    pub cols: Vec<String>,
    pub pred: Option<String>,
    pub at: Loc,
}

/// A foreign key: these columns refer to `table`'s `refs` (empty: its primary key).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fk {
    pub cols: Vec<String>,
    pub table: String,
    pub refs: Vec<String>,
}

/// One table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// The name without its schema and without a table prefix that the code adds.
    pub name: String,
    pub schema: Option<String>,
    pub quoted: bool,
    /// The code adds a prefix to the name (`_DB_PREFIX_."orders"`, `{$prefix}orders`).
    pub prefixed: bool,
    pub cols: Vec<Col>,
    pub pk: Vec<String>,
    pub uniques: Vec<Uniq>,
    pub fks: Vec<Fk>,
    /// Table-level `CHECK` constraints, as written.
    pub checks: Vec<String>,
    pub at: Loc,
    /// Which front end declared it: `sql`, `laravel`, `django`, `sqlalchemy`.
    pub source: &'static str,
}

impl Table {
    pub fn col(&self, name: &str) -> Option<&Col> {
        self.cols.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }
    fn col_mut(&mut self, name: &str) -> Option<&mut Col> {
        self.cols
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
    /// Add a column, or update the one of that name.
    pub fn put_col(&mut self, c: Col) {
        match self.col_mut(&c.name) {
            Some(old) => *old = c,
            None => self.cols.push(c),
        }
    }
    /// A key of the table's identity: schema and name, lower case.
    pub fn key(&self) -> String {
        key_of(self.schema.as_deref(), &self.name)
    }
}

pub fn key_of(schema: Option<&str>, name: &str) -> String {
    match schema {
        Some(s) if !s.is_empty() && s != "public" && s != "dbo" => {
            format!("{}.{}", s.to_lowercase(), name.to_lowercase())
        }
        _ => name.to_lowercase(),
    }
}

/// What a repository declares.
#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub tables: Vec<Table>,
    /// Signs of the dialect in the statements: (PostgreSQL, MySQL).
    pub votes: (usize, usize),
    /// The abstract model classes read so far, whose fields their subclasses inherit (Django's
    /// `class Meta: abstract = True`, an `@MappedSuperclass`, a base struct): the class name and
    /// its file, line, body and the classes it extends.
    pub bases: std::collections::BTreeMap<String, (String, usize, String, String)>,
    /// The codes of a column's values that mark a row that no longer counts, read from a model
    /// before its table (Rails' `enum status: { canceled: 2 }`): (table, column, codes).
    pub dead_later: Vec<(String, String, Vec<String>)>,
}

impl Schema {
    /// Give the columns the codes of [`Schema::dead_later`], once every table is read.
    pub fn settle(&mut self) {
        for (t, c, v) in std::mem::take(&mut self.dead_later) {
            if let Some(col) = self
                .table_mut(&t)
                .and_then(|t| t.cols.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&c)))
            {
                for x in v {
                    if !col.dead.contains(&x) {
                        col.dead.push(x);
                    }
                }
            }
        }
    }
}

impl Schema {
    pub fn table(&self, key: &str) -> Option<&Table> {
        let k = key.to_lowercase();
        self.tables
            .iter()
            .find(|t| t.key() == k)
            .or_else(|| self.tables.iter().find(|t| t.name.to_lowercase() == k))
    }
    pub fn table_mut(&mut self, key: &str) -> Option<&mut Table> {
        let k = key.to_lowercase();
        let i = self
            .tables
            .iter()
            .position(|t| t.key() == k)
            .or_else(|| self.tables.iter().position(|t| t.name.to_lowercase() == k))?;
        Some(&mut self.tables[i])
    }
    /// A table declared again replaces the old one, except that what a model declares is
    /// merged into what the migrations declared (a model lists the current columns).
    pub fn put(&mut self, t: Table) {
        let k = t.key();
        match self.tables.iter().position(|x| x.key() == k) {
            Some(i) if t.source != "sql" || self.tables[i].source != "sql" => {
                let old = &mut self.tables[i];
                for c in t.cols {
                    match old
                        .cols
                        .iter()
                        .position(|x| x.name.eq_ignore_ascii_case(&c.name))
                    {
                        Some(j) => {
                            // keep the first place it was declared, take what is known now
                            let at = old.cols[j].at.clone();
                            old.cols[j] = Col { at, ..c };
                        }
                        None => old.cols.push(c),
                    }
                }
                if old.pk.is_empty() {
                    old.pk = t.pk;
                }
                for u in t.uniques {
                    if !old
                        .uniques
                        .iter()
                        .any(|x| x.cols == u.cols && x.pred == u.pred)
                    {
                        old.uniques.push(u);
                    }
                }
                for f in t.fks {
                    if !old.fks.contains(&f) {
                        old.fks.push(f);
                    }
                }
                old.checks.extend(t.checks);
                old.prefixed |= t.prefixed;
            }
            Some(i) => self.tables[i] = t,
            None => self.tables.push(t),
        }
    }
    pub fn drop_table(&mut self, key: &str) {
        let k = key.to_lowercase();
        self.tables
            .retain(|t| t.key() != k && t.name.to_lowercase() != k);
    }
}

// ---------------------------------------------------------------- tokens

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    /// A name or a keyword, and whether it was quoted.
    Id(String, bool),
    Str(String),
    Num(String),
    P(char),
}

impl Tok {
    fn kw(&self, w: &str) -> bool {
        matches!(self, Tok::Id(s, false) if s.eq_ignore_ascii_case(w))
    }
    fn text(&self) -> String {
        match self {
            Tok::Id(s, true) => format!("\"{s}\""),
            Tok::Id(s, false) => s.clone(),
            Tok::Str(s) => format!("'{}'", s.replace('\'', "''")),
            Tok::Num(s) => s.clone(),
            Tok::P(c) => c.to_string(),
        }
    }
}

/// The tokens of one statement. A backslash escapes the next character (statements inside code
/// strings: `\'` and `\"`); `--` and `#` comments end at the line's end.
pub fn lex(s: &str) -> Vec<Tok> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' {
            i += 2;
            continue;
        }
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '-' && c.get(i + 1) == Some(&'-') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if ch == '\'' {
            let mut v = String::new();
            i += 1;
            while i < c.len() {
                if c[i] == '\\' && i + 1 < c.len() {
                    v.push(c[i + 1]);
                    i += 2;
                    continue;
                }
                if c[i] == '\'' {
                    if c.get(i + 1) == Some(&'\'') {
                        v.push('\'');
                        i += 2;
                        continue;
                    }
                    break;
                }
                v.push(c[i]);
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(v));
            continue;
        }
        if ch == '"' || ch == '`' || ch == '[' {
            let end = if ch == '[' { ']' } else { ch };
            let mut v = String::new();
            i += 1;
            while i < c.len() && c[i] != end {
                if c[i] == '\\' {
                    i += 1;
                    continue;
                }
                v.push(c[i]);
                i += 1;
            }
            i += 1;
            out.push(Tok::Id(v, ch == '"'));
            continue;
        }
        if ch.is_ascii_digit() {
            let mut v = String::new();
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.') {
                v.push(c[i]);
                i += 1;
            }
            out.push(Tok::Num(v));
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' || ch == '$' {
            let mut v = String::new();
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$') {
                v.push(c[i]);
                i += 1;
            }
            out.push(Tok::Id(v, false));
            continue;
        }
        out.push(Tok::P(ch));
        i += 1;
    }
    out
}

/// The text of tokens, joined for a predicate or a check expression.
pub fn join(t: &[Tok]) -> String {
    let mut s = String::new();
    for (i, x) in t.iter().enumerate() {
        let tight =
            matches!(x, Tok::P(')' | ',' | '.')) || i > 0 && matches!(t[i - 1], Tok::P('(' | '.'));
        if i > 0 && !tight {
            s.push(' ');
        }
        s.push_str(&x.text());
    }
    s
}

/// The top-level parts of a parenthesized list, split at its commas; `t[0]` is the `(`.
/// Returns the parts and the index after the closing parenthesis.
fn paren_parts(t: &[Tok], start: usize) -> (Vec<Vec<Tok>>, usize) {
    let mut parts = vec![Vec::new()];
    let mut depth = 0;
    let mut i = start;
    while i < t.len() {
        match &t[i] {
            Tok::P('(') => {
                depth += 1;
                if depth > 1 {
                    parts.last_mut().expect("one").push(t[i].clone());
                }
            }
            Tok::P(')') => {
                depth -= 1;
                if depth == 0 {
                    return (parts, i + 1);
                }
                parts.last_mut().expect("one").push(t[i].clone());
            }
            Tok::P(',') if depth == 1 => parts.push(Vec::new()),
            x => parts.last_mut().expect("one").push(x.clone()),
        }
        i += 1;
    }
    (parts, i)
}

/// The names of a column list `(a, b, c)`; an expression keeps its text.
fn names_of(parts: &[Vec<Tok>]) -> Vec<String> {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| match p.first() {
            Some(Tok::Id(n, _))
                if p.len() == 1 || p.get(1).is_some_and(|x| x.kw("asc") || x.kw("desc")) =>
            {
                n.clone()
            }
            _ => join(p),
        })
        .collect()
}

/// A possibly qualified name at `t[i]`: (schema, name, quoted, next index).
fn qname(t: &[Tok], i: usize) -> Option<(Option<String>, String, bool, usize)> {
    let Some(Tok::Id(a, qa)) = t.get(i) else {
        return None;
    };
    if t.get(i + 1) == Some(&Tok::P('.')) {
        if let Some(Tok::Id(b, qb)) = t.get(i + 2) {
            return Some((Some(a.clone()), b.clone(), *qb, i + 3));
        }
    }
    Some((None, a.clone(), *qa, i + 1))
}

fn skip_kws(t: &[Tok], mut i: usize, kws: &[&str]) -> usize {
    while t.get(i).is_some_and(|x| kws.iter().any(|k| x.kw(k))) {
        i += 1;
    }
    i
}

const TYPE_STOP: &[&str] = &[
    "not",
    "null",
    "default",
    "primary",
    "unique",
    "references",
    "check",
    "constraint",
    "collate",
    "auto_increment",
    "autoincrement",
    "generated",
    "comment",
    "on",
    "unsigned",
    "signed",
    "zerofill",
    "charset",
    "identity",
    "key",
    "as",
    "array",
    "with",
    "without",
    "storage",
    "invisible",
    "visible",
    "serial",
];

/// One column definition, from its tokens (the name first).
fn column_def(p: &[Tok], at: &Loc, t: &mut Table) -> Option<Col> {
    let Some(Tok::Id(name, quoted)) = p.first() else {
        return None;
    };
    let mut c = Col {
        name: name.clone(),
        quoted: *quoted,
        nullable: true,
        at: at.clone(),
        ..Col::default()
    };
    let mut i = 1;
    let mut ty = Vec::new();
    while let Some(x) = p.get(i) {
        match x {
            // MySQL's `CHARACTER SET utf8` after the type
            Tok::Id(w, false)
                if w.eq_ignore_ascii_case("character")
                    && p.get(i + 1).is_some_and(|y| y.kw("set")) =>
            {
                break
            }
            // `integer[]`: the lexer reads `[]` as an empty bracketed name
            Tok::Id(w, false) if w.is_empty() && !ty.is_empty() => {
                c.array = true;
                i += 1;
            }
            Tok::Id(w, false) if w.eq_ignore_ascii_case("array") && !ty.is_empty() => {
                c.array = true;
                i += 1;
            }
            Tok::Id(w, false) if !TYPE_STOP.contains(&w.to_lowercase().as_str()) => {
                ty.push(w.to_lowercase());
                i += 1;
            }
            Tok::Id(w, true) if ty.is_empty() => {
                // a user-defined type, quoted (PostgreSQL's enums)
                ty.push(w.to_lowercase());
                i += 1;
            }
            Tok::P('(') => {
                let (_, j) = paren_parts(p, i);
                i = j;
            }
            Tok::P('[') | Tok::P(']') => i += 1,
            _ => break,
        }
    }
    if ty.is_empty() && !p.get(1).is_some_and(|x| x.kw("serial")) {
        // `name REFERENCES ...` without a type happens; a part that is no column has no type
        if !p.iter().any(|x| x.kw("references")) {
            return None;
        }
    }
    c.ty = ty.join(" ");
    if p.iter().any(|x| x.kw("serial") || x.kw("bigserial")) {
        c.ty = "serial".into();
    }
    while i < p.len() {
        let x = &p[i];
        if x.kw("not") && p.get(i + 1).is_some_and(|y| y.kw("null")) {
            c.nullable = false;
            i += 2;
            continue;
        }
        if x.kw("unsigned") {
            c.unsigned = true;
        } else if x.kw("default") {
            c.has_default = true;
        } else if x.kw("primary") {
            t.pk = vec![c.name.clone()];
            c.nullable = false;
        } else if x.kw("unique") {
            t.uniques.push(Uniq {
                name: None,
                cols: vec![c.name.clone()],
                pred: None,
                at: at.clone(),
            });
        } else if x.kw("references") {
            if let Some((sch, tn, _, j)) = qname(p, i + 1) {
                let refs = if p.get(j) == Some(&Tok::P('(')) {
                    names_of(&paren_parts(p, j).0)
                } else {
                    Vec::new()
                };
                t.fks.push(Fk {
                    cols: vec![c.name.clone()],
                    table: key_of(sch.as_deref(), &tn),
                    refs,
                });
            }
        } else if x.kw("check") && p.get(i + 1) == Some(&Tok::P('(')) {
            let (parts, j) = paren_parts(p, i + 1);
            let txt: Vec<String> = parts.iter().map(|q| join(q)).collect();
            c.check = Some(txt.join(", "));
            i = j;
            continue;
        } else if x.kw("auto_increment")
            || x.kw("autoincrement")
            || x.kw("identity")
            || x.kw("generated")
        {
            c.has_default = true;
        }
        i += 1;
    }
    if c.ty.contains("serial") {
        c.has_default = true;
    }
    Some(c)
}

/// A table-level constraint or key; returns false when the part is no constraint.
fn table_constraint(p: &[Tok], at: &Loc, t: &mut Table) -> bool {
    let mut i = 0;
    let mut cname = None;
    if p.first().is_some_and(|x| x.kw("constraint")) {
        if let Some(Tok::Id(n, _)) = p.get(1) {
            cname = Some(n.clone());
        }
        i = 2;
    }
    let Some(x) = p.get(i) else {
        return cname.is_some();
    };
    let open = |from: usize| {
        p.iter()
            .skip(from)
            .position(|y| *y == Tok::P('('))
            .map(|k| k + from)
    };
    if x.kw("primary") {
        if let Some(o) = open(i) {
            t.pk = names_of(&paren_parts(p, o).0);
        }
        return true;
    }
    if x.kw("unique") {
        if let Some(o) = open(i) {
            t.uniques.push(Uniq {
                name: cname.or_else(|| match p.get(i + 1) {
                    Some(Tok::Id(n, _)) if !p[i + 1].kw("key") && !p[i + 1].kw("index") => {
                        Some(n.clone())
                    }
                    _ => None,
                }),
                cols: names_of(&paren_parts(p, o).0),
                pred: None,
                at: at.clone(),
            });
        }
        return true;
    }
    if x.kw("foreign") {
        if let Some(o) = open(i) {
            let (cols, j) = paren_parts(p, o);
            let r = p
                .iter()
                .skip(j)
                .position(|y| y.kw("references"))
                .map(|k| k + j);
            if let Some(r) = r {
                if let Some((sch, tn, _, k)) = qname(p, r + 1) {
                    let refs = if p.get(k) == Some(&Tok::P('(')) {
                        names_of(&paren_parts(p, k).0)
                    } else {
                        Vec::new()
                    };
                    t.fks.push(Fk {
                        cols: names_of(&cols),
                        table: key_of(sch.as_deref(), &tn),
                        refs,
                    });
                }
            }
        }
        return true;
    }
    if x.kw("check") {
        if let Some(o) = open(i) {
            let (parts, _) = paren_parts(p, o);
            let txt: Vec<String> = parts.iter().map(|q| join(q)).collect();
            t.checks.push(txt.join(", "));
        }
        return true;
    }
    if x.kw("key")
        || x.kw("index")
        || x.kw("fulltext")
        || x.kw("spatial")
        || x.kw("exclude")
        || x.kw("period")
        || x.kw("like")
    {
        return true;
    }
    cname.is_some()
}

/// Apply one statement (its tokens) to the schema. `prefixed` says that the table's name had a
/// prefix that the code adds.
pub fn apply(s: &mut Schema, t: &[Tok], at: &Loc, prefixed: bool) {
    let lower: Vec<String> = t
        .iter()
        .take(4)
        .map(|x| match x {
            Tok::Id(w, false) => w.to_lowercase(),
            _ => String::new(),
        })
        .collect();
    let w = |i: usize| lower.get(i).map(String::as_str).unwrap_or("");
    vote(s, t);
    if w(0) == "create" {
        let mut i = 1;
        i = skip_kws(
            t,
            i,
            &[
                "or",
                "replace",
                "temporary",
                "temp",
                "unlogged",
                "global",
                "local",
            ],
        );
        if t.get(i).is_some_and(|x| x.kw("table")) {
            create_table(s, t, i + 1, at, prefixed);
        } else if t.get(i).is_some_and(|x| x.kw("unique"))
            && t.get(i + 1).is_some_and(|x| x.kw("index"))
        {
            create_index(s, t, i + 2, at, true);
        } else if t.get(i).is_some_and(|x| x.kw("index")) {
            create_index(s, t, i + 1, at, false);
        }
    } else if w(0) == "alter" && w(1) == "table" {
        alter_table(s, t, 2, at);
    } else if w(0) == "drop" && w(1) == "table" {
        let mut i = skip_kws(t, 2, &["if", "exists"]);
        while let Some((sch, n, _, j)) = qname(t, i) {
            s.drop_table(&key_of(sch.as_deref(), &n));
            if t.get(j) == Some(&Tok::P(',')) {
                i = j + 1;
            } else {
                break;
            }
        }
    } else if w(0) == "drop" && w(1) == "index" {
        let i = skip_kws(t, 2, &["concurrently", "if", "exists"]);
        if let Some((_, n, _, _)) = qname(t, i) {
            for tb in &mut s.tables {
                tb.uniques.retain(|u| u.name.as_deref() != Some(n.as_str()));
            }
        }
    } else if w(0) == "rename" && w(1) == "table" {
        if let (Some((sa, a, _, j)), true) = (qname(t, 2), true) {
            if t.get(j).is_some_and(|x| x.kw("to")) {
                if let Some((_, b, qb, _)) = qname(t, j + 1) {
                    if let Some(tb) = s.table_mut(&key_of(sa.as_deref(), &a)) {
                        tb.name = b;
                        tb.quoted = qb;
                    }
                }
            }
        }
    }
}

fn vote(s: &mut Schema, t: &[Tok]) {
    for x in t {
        match x {
            Tok::Id(w, false) => {
                let l = w.to_lowercase();
                if matches!(
                    l.as_str(),
                    "engine"
                        | "auto_increment"
                        | "unsigned"
                        | "tinyint"
                        | "mediumtext"
                        | "longtext"
                        | "datetime"
                ) {
                    s.votes.1 += 1;
                }
                if matches!(
                    l.as_str(),
                    "serial"
                        | "bigserial"
                        | "timestamptz"
                        | "jsonb"
                        | "bytea"
                        | "uuid"
                        | "identity"
                ) {
                    s.votes.0 += 1;
                }
            }
            Tok::Id(_, true) => s.votes.0 += 1,
            _ => {}
        }
    }
}

fn create_table(s: &mut Schema, t: &[Tok], i: usize, at: &Loc, prefixed: bool) {
    let i = skip_kws(t, i, &["if", "not", "exists"]);
    let Some((sch, name, quoted, j)) = qname(t, i) else {
        return;
    };
    if t.get(j) != Some(&Tok::P('(')) {
        return; // CREATE TABLE ... AS SELECT, LIKE, a partition
    }
    let mut tb = Table {
        name,
        schema: sch,
        quoted,
        prefixed,
        at: at.clone(),
        source: "sql",
        ..Table::default()
    };
    let (parts, _) = paren_parts(t, j);
    for p in parts {
        if p.is_empty() {
            continue;
        }
        if table_constraint(&p, at, &mut tb) {
            continue;
        }
        if let Some(c) = column_def(&p, at, &mut tb) {
            tb.put_col(c);
        }
    }
    if tb.cols.is_empty() {
        return;
    }
    s.put(tb);
}

fn create_index(s: &mut Schema, t: &[Tok], i: usize, at: &Loc, unique: bool) {
    let mut i = skip_kws(t, i, &["concurrently", "if", "not", "exists"]);
    let mut name = None;
    if !t.get(i).is_some_and(|x| x.kw("on")) {
        if let Some((_, n, _, j)) = qname(t, i) {
            name = Some(n);
            i = j;
        }
    }
    if !t.get(i).is_some_and(|x| x.kw("on")) {
        return;
    }
    let i = skip_kws(t, i + 1, &["only"]);
    let Some((sch, tn, _, mut j)) = qname(t, i) else {
        return;
    };
    if t.get(j).is_some_and(|x| x.kw("using")) {
        j += 2;
    }
    if t.get(j) != Some(&Tok::P('(')) {
        return;
    }
    let (parts, k) = paren_parts(t, j);
    let pred = t
        .iter()
        .skip(k)
        .position(|x| x.kw("where"))
        .map(|w| join(&t[k + w + 1..]));
    if !unique {
        return;
    }
    if let Some(tb) = s.table_mut(&key_of(sch.as_deref(), &tn)) {
        tb.uniques.push(Uniq {
            name,
            cols: names_of(&parts),
            pred: pred.filter(|p| !p.is_empty()),
            at: at.clone(),
        });
    }
}

fn alter_table(s: &mut Schema, t: &[Tok], i: usize, at: &Loc) {
    let i = skip_kws(t, i, &["if", "exists", "only"]);
    let Some((sch, tn, _, j)) = qname(t, i) else {
        return;
    };
    let key = key_of(sch.as_deref(), &tn);
    // the actions, split at the top-level commas
    let mut actions: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut depth = 0;
    for x in &t[j..] {
        match x {
            Tok::P('(') => depth += 1,
            Tok::P(')') => depth -= 1,
            Tok::P(',') if depth == 0 => {
                actions.push(Vec::new());
                continue;
            }
            _ => {}
        }
        actions.last_mut().expect("one").push(x.clone());
    }
    for a in actions {
        let Some(tb) = s.table_mut(&key) else {
            return;
        };
        let k0 = a.first();
        if k0.is_some_and(|x| x.kw("add")) {
            let mut k = 1;
            if a.get(k).is_some_and(|x| x.kw("column")) {
                k += 1;
            }
            k = skip_kws(&a, k, &["if", "not", "exists"]);
            let rest = &a[k..];
            if table_constraint(rest, at, tb) {
                continue;
            }
            if let Some(c) = column_def(rest, at, tb) {
                tb.put_col(c);
            }
        } else if k0.is_some_and(|x| x.kw("drop")) {
            if a.get(1)
                .is_some_and(|x| x.kw("constraint") || x.kw("index") || x.kw("key"))
            {
                let k = skip_kws(&a, 2, &["if", "exists"]);
                if let Some(Tok::Id(n, _)) = a.get(k) {
                    tb.uniques.retain(|u| u.name.as_deref() != Some(n.as_str()));
                }
                continue;
            }
            let mut k = 1;
            if a.get(k).is_some_and(|x| x.kw("column")) {
                k += 1;
            }
            k = skip_kws(&a, k, &["if", "exists"]);
            if let Some(Tok::Id(n, _)) = a.get(k) {
                if !["primary", "foreign", "check", "default"].contains(&n.to_lowercase().as_str())
                {
                    tb.cols.retain(|c| !c.name.eq_ignore_ascii_case(n));
                }
            }
        } else if k0.is_some_and(|x| x.kw("rename")) {
            let mut k = 1;
            if a.get(k).is_some_and(|x| x.kw("column")) {
                k += 1;
            }
            if a.get(k).is_some_and(|x| x.kw("to")) {
                if let Some(Tok::Id(n, q)) = a.get(k + 1) {
                    tb.name = n.clone();
                    tb.quoted = *q;
                }
                continue;
            }
            if let (Some(Tok::Id(old, _)), true, Some(Tok::Id(new, q))) = (
                a.get(k),
                a.get(k + 1).is_some_and(|x| x.kw("to")),
                a.get(k + 2),
            ) {
                if let Some(c) = tb.col_mut(old) {
                    c.name = new.clone();
                    c.quoted = *q;
                }
            }
        } else if k0.is_some_and(|x| x.kw("change")) {
            // MySQL: CHANGE [COLUMN] old new type ...
            let mut k = 1;
            if a.get(k).is_some_and(|x| x.kw("column")) {
                k += 1;
            }
            if let Some(Tok::Id(old, _)) = a.get(k) {
                let old = old.clone();
                if let Some(c) = column_def(&a[k + 1..], at, tb) {
                    let first = tb.col(&old).map(|x| x.at.clone());
                    tb.cols.retain(|x| !x.name.eq_ignore_ascii_case(&old));
                    tb.put_col(Col {
                        at: first.unwrap_or(c.at.clone()),
                        ..c
                    });
                }
            }
        } else if k0.is_some_and(|x| x.kw("modify")) {
            let mut k = 1;
            if a.get(k).is_some_and(|x| x.kw("column")) {
                k += 1;
            }
            if let Some(c) = column_def(&a[k..], at, tb) {
                let first = tb.col(&c.name).map(|x| x.at.clone());
                tb.put_col(Col {
                    at: first.unwrap_or(c.at.clone()),
                    ..c
                });
            }
        } else if k0.is_some_and(|x| x.kw("alter")) {
            let mut k = 1;
            if a.get(k).is_some_and(|x| x.kw("column")) {
                k += 1;
            }
            if let Some(Tok::Id(n, _)) = a.get(k) {
                let n = n.clone();
                let set = a.get(k + 1).is_some_and(|x| x.kw("set"));
                let drop = a.get(k + 1).is_some_and(|x| x.kw("drop"));
                let notnull = a.get(k + 2).is_some_and(|x| x.kw("not"));
                let dflt = a.get(k + 2).is_some_and(|x| x.kw("default"));
                if let Some(c) = tb.col_mut(&n) {
                    if notnull {
                        c.nullable = !set;
                    }
                    if dflt {
                        c.has_default = set;
                    }
                    if !set && !drop && a.get(k + 1).is_some_and(|x| x.kw("type")) {
                        if let Some(Tok::Id(ty, _)) = a.get(k + 2) {
                            c.ty = ty.to_lowercase();
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- statements in any text

/// A placeholder of a table prefix inside a name (`_DB_PREFIX_`, `{$prefix}`, `${prefix}`,
/// `%s`, `#__`, `{prefix}`).
fn prefix_marker(raw: &str) -> bool {
    let l = raw.to_lowercase();
    l.contains("prefix")
        || l.contains("%s")
        || l.contains("#__")
        || l.contains("{$")
        || l.contains("${")
}

/// The name of a table as the code writes it between `TABLE` and `(`, cleaned: (the name, the
/// code adds a prefix). None when it is built at run time from something else.
fn clean_name(raw: &str) -> Option<(String, bool)> {
    let r = raw.trim();
    let mut prefixed = false;
    let mut s = r.to_string();
    if prefix_marker(r) {
        prefixed = true;
        // the part after the last placeholder
        let l = r.to_lowercase();
        let ends = [
            l.rfind("prefix").map(|i| i + "prefix".len()),
            l.rfind("%s").map(|i| i + 2),
            l.rfind("#__").map(|i| i + 3),
            l.rfind('}').map(|i| i + 1),
        ];
        let cut = ends.iter().flatten().copied().max().unwrap_or(0);
        s = r[cut..].to_string();
        s = s
            .trim_start_matches(|c: char| "_.\"'+ `}".contains(c))
            .to_string();
    }
    let s = s.trim_matches(|c: char| " `\"'[]".contains(c)).to_string();
    // schema.table with quotes around each part
    let s = s
        .replace("`.`", ".")
        .replace("\".\"", ".")
        .replace("].[", ".");
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '-')
    {
        return None;
    }
    Some((s, prefixed))
}

const STARTS: &[&str] = &["create", "alter", "drop", "rename"];

/// Every DDL statement in `text` applied to the schema, in order. `sql_file`: the text is SQL
/// (statements end at `;`); else statements are inside the strings of code, and each ends at
/// its `;` or at the end of the string it starts in.
pub fn scan_text(s: &mut Schema, text: &str, file: &str, sql_file: bool) -> usize {
    let lower = text.to_lowercase();
    let b = lower.as_bytes();
    let mut n = 0;
    let mut i = 0;
    // the next place of each starting word, found again only when the scan has passed it (a
    // search from every statement would read a large schema file once per statement)
    let mut next: Vec<Option<usize>> = STARTS.iter().map(|w| lower.find(w)).collect();
    let (mut seen, mut seen_line) = (0usize, 1usize);
    while i < b.len() {
        for (w, x) in STARTS.iter().zip(next.iter_mut()) {
            if x.is_some_and(|p| p < i) {
                *x = lower.get(i..).and_then(|r| r.find(w)).map(|p| p + i);
            }
        }
        let Some(k) = next.iter().flatten().min().copied() else {
            break;
        };
        i = k + 1;
        if k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_') {
            continue;
        }
        // the statement's kind: the next words
        let head: String = lower[k..].chars().take(80).collect();
        let words: Vec<&str> = head
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty())
            .take(4)
            .collect();
        let kind = match words.as_slice() {
            ["create", "table", ..] | ["create", "unlogged", "table", ..] => "table",
            ["create", "unique", "index", ..] | ["create", "index", ..] => "index",
            ["alter", "table", ..] => "alter",
            ["drop", "table", ..] | ["drop", "index", ..] | ["rename", "table", ..] => "other",
            _ => continue,
        };
        // a temporary table in a test helper or a down migration is no app table
        if head.starts_with("create temporary") {
            continue;
        }
        // the delimiter of the string the statement starts in
        let quote = if sql_file {
            None
        } else {
            text[..k]
                .chars()
                .rev()
                .find(|c| !c.is_whitespace())
                .filter(|c| matches!(c, '"' | '\'' | '`'))
        };
        if k >= seen {
            seen_line += text.get(seen..k).map_or(0, |x| x.matches('\n').count());
            seen = k;
        }
        let line = seen_line;
        let at = Loc {
            file: file.to_string(),
            line,
        };
        let (stmt, end) = if kind == "table" {
            match table_extent(text, k) {
                Some(x) => x,
                None => continue,
            }
        } else {
            statement_extent(text, k, quote)
        };
        i = end.max(k + 1);
        let (stmt, prefixed) = match normalize_name(&stmt, kind) {
            Some(x) => x,
            None => continue,
        };
        let toks = lex(&stmt);
        apply(s, &toks, &at, prefixed);
        n += 1;
    }
    n
}

/// `CREATE TABLE name (...)`: the statement up to its closing parenthesis, and the end. The
/// parenthesis count skips SQL strings and escaped characters.
fn table_extent(text: &str, k: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let open = text[k..].find('(')? + k;
    if open - k > 400 {
        return None;
    }
    let mut depth = 0;
    let mut i = open;
    let mut in_str = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if in_str {
            if c == b'\'' {
                in_str = false;
            }
        } else if c == b'\'' {
            in_str = true;
        } else if c == b'(' {
            depth += 1;
        } else if c == b')' {
            depth -= 1;
            if depth == 0 {
                return Some((text[k..=i].to_string(), i + 1));
            }
        }
        if i - k > 200_000 {
            return None;
        }
        i += 1;
    }
    None
}

/// Any other statement: up to `;`, or the end of its string in code, at most 8000 characters.
fn statement_extent(text: &str, k: usize, quote: Option<char>) -> (String, usize) {
    let bytes = text.as_bytes();
    let mut i = k;
    let mut in_str = false;
    while i < bytes.len() && i - k < 8000 {
        let c = bytes[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == b'\'' && quote != Some('\'') {
            in_str = !in_str;
        } else if !in_str && c == b';' {
            break;
        } else if let Some(q) = quote {
            if c as char == q {
                // `"ALTER TABLE `" . PREFIX . "orders` ADD ..."`: the string goes on after a
                // concatenation of a name
                let rest = &text[i + 1..];
                let t = rest.trim_start();
                if t.starts_with('.') || t.starts_with('+') {
                    let near = &t[..t.len().min(80)];
                    if let Some(o) = near[1..].find(q) {
                        let between = &near[1..1 + o];
                        if between
                            .chars()
                            .all(|ch| ch.is_alphanumeric() || "_$.+ ->:()".contains(ch))
                        {
                            i = text.len() - t.len() + 1 + o + 1;
                            continue;
                        }
                    }
                }
                break;
            }
        }
        i += 1;
    }
    let i = i.min(bytes.len());
    (text[k..i].to_string(), i)
}

/// The statement with its table name cleaned of the code around it (a prefix placeholder, string
/// concatenation), and whether the name had a prefix.
fn normalize_name(stmt: &str, kind: &str) -> Option<(String, bool)> {
    let l = stmt.to_lowercase();
    // the end of the keywords before the name
    let kws: &[&str] = match kind {
        "index" => return index_name(stmt),
        "table" => &["create", "table", "if", "not", "exists", "unlogged"],
        "alter" => &["alter", "table", "if", "exists", "only"],
        _ => return Some((stmt.to_string(), false)),
    };
    let mut pos = 0;
    let lb = l.as_bytes();
    loop {
        while pos < lb.len() && lb[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let rest = &l[pos..];
        match kws.iter().find(|w| {
            rest.starts_with(*w)
                && !rest[w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        }) {
            Some(w) => pos += w.len(),
            None => break,
        }
    }
    // the name runs to `(` (create) or to the first space after a name-like part (alter)
    let after = &stmt[pos..];
    let end = if kind == "table" {
        after.find('(')?
    } else {
        name_end(after)
    };
    let (name, prefixed) = clean_name(&after[..end])?;
    let quoted_name = name
        .split('.')
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(".");
    // keep the original quoting style for PostgreSQL's case: a name quoted with "
    let raw = &after[..end];
    let q = if raw.contains('"') && !prefix_marker(raw) {
        name.split('.')
            .map(|p| format!("\"{p}\""))
            .collect::<Vec<_>>()
            .join(".")
    } else {
        quoted_name
    };
    Some((format!("{} {q} {}", &stmt[..pos], &after[end..]), prefixed))
}

/// The end of a table name in `ALTER TABLE <name> ...`: the name may hold a prefix's
/// concatenation (`"._DB_PREFIX_."orders`), so it ends at the first space outside quotes after
/// some name characters.
fn name_end(s: &str) -> usize {
    let mut seen = false;
    let mut q: Option<char> = None;
    for (i, c) in s.char_indices() {
        match q {
            Some(x) if c == x => q = None,
            Some(_) => {}
            None if c == '`' || c == '"' || c == '[' => {
                q = Some(if c == '[' { ']' } else { c });
                seen = true;
            }
            None if c.is_whitespace() && seen => return i,
            None if c.is_alphanumeric() || c == '_' => seen = true,
            None => {}
        }
    }
    s.len()
}

/// `CREATE [UNIQUE] INDEX name ON <table> ...`: the table's name cleaned.
fn index_name(stmt: &str) -> Option<(String, bool)> {
    let l = stmt.to_lowercase();
    let on = l.find(" on ")? + 4;
    let after = &stmt[on..];
    let end = after.find('(')?;
    let mut name_part = after[..end].trim().to_string();
    let mut using = String::new();
    if let Some(u) = name_part.to_lowercase().find(" using ") {
        using = name_part[u..].to_string();
        name_part = name_part[..u].to_string();
    }
    let only = name_part.to_lowercase().starts_with("only ");
    let np = if only {
        &name_part[5..]
    } else {
        &name_part[..]
    };
    let (name, prefixed) = clean_name(np)?;
    let q = if np.contains('"') && !prefix_marker(np) {
        name.split('.')
            .map(|p| format!("\"{p}\""))
            .collect::<Vec<_>>()
            .join(".")
    } else {
        name.split('.')
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(".")
    };
    Some((
        format!("{}{q}{using} {}", &stmt[..on], &after[end..]),
        prefixed,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str, sql: bool) -> Schema {
        let mut s = Schema::default();
        scan_text(&mut s, text, "f", sql);
        s
    }

    #[test]
    fn create_table_in_sql() {
        let s = one(
            "CREATE TABLE product_inventory (\n  \"product_inventory_id\" INT GENERATED ALWAYS AS IDENTITY (START WITH 1 INCREMENT BY 1) PRIMARY KEY,\n  \"qty\" INT NOT NULL DEFAULT 0,\n  \"manage_stock\" BOOLEAN NOT NULL DEFAULT false,\n  CONSTRAINT \"FK\" FOREIGN KEY (\"product_inventory_product_id\") REFERENCES \"product\" (\"product_id\") ON DELETE CASCADE,\n  CONSTRAINT \"U\" UNIQUE (\"product_inventory_product_id\")\n);",
            true,
        );
        let t = s.table("product_inventory").unwrap();
        assert_eq!(t.pk, vec!["product_inventory_id"]);
        let q = t.col("qty").unwrap();
        assert_eq!(q.ty, "int");
        assert!(!q.nullable && q.has_default);
        assert_eq!(t.fks[0].table, "product");
        assert_eq!(t.uniques[0].cols, vec!["product_inventory_product_id"]);
        assert_eq!(t.col("manage_stock").unwrap().ty, "boolean");
    }

    #[test]
    fn statements_in_code_strings_with_a_prefix() {
        let php = "$sql = array(\n  \"CREATE TABLE IF NOT EXISTS `\"._DB_PREFIX_.\"hotel_booking_detail` (\n    `id` int(11) NOT NULL AUTO_INCREMENT,\n    `id_room` int(11) NOT NULL,\n    `date_from` datetime NOT NULL,\n    `total` decimal(20,6) NOT NULL DEFAULT '0.000000',\n    PRIMARY KEY (`id`)\n  ) ENGINE=\"._MYSQL_ENGINE_.\" DEFAULT CHARSET=utf8;\",\n  \"ALTER TABLE `\"._DB_PREFIX_.\"hotel_booking_detail` ADD `is_back_order` tinyint(4) NOT NULL\",\n);";
        let s = one(php, false);
        let t = s.table("hotel_booking_detail").unwrap();
        assert!(t.prefixed);
        assert_eq!(t.pk, vec!["id"]);
        assert!(t.col("is_back_order").is_some());
        assert!(t.col("total").is_some());
        assert!(s.votes.1 > 0);
    }

    #[test]
    fn escaped_quotes_and_alter_and_unique_index() {
        let php = "$this->addSql('CREATE TABLE tt2_users (id INT AUTO_INCREMENT NOT NULL, roles LONGTEXT NOT NULL COMMENT \\'(DC2Type:array)\\', UNIQUE INDEX UNIQ_X (name), PRIMARY KEY(id)) ENGINE = InnoDB');\n$this->addSql('ALTER TABLE tt2_users ADD name VARCHAR(60) NOT NULL, DROP roles');";
        let s = one(php, false);
        let t = s.table("tt2_users").unwrap();
        assert!(t.col("roles").is_none(), "{:?}", t.cols);
        assert!(t.col("name").is_some());
        assert_eq!(t.uniques[0].cols, vec!["name"]);
        let js = "await queryRunner.query(`CREATE TABLE \"poll_vote\" (\"id\" character varying(32) NOT NULL, \"userId\" character varying(32) NOT NULL, \"noteId\" character varying(32) NOT NULL, \"choice\" integer NOT NULL, CONSTRAINT \"PK\" PRIMARY KEY (\"id\"))`);\nawait queryRunner.query(`CREATE UNIQUE INDEX \"IDX_5\" ON \"poll_vote\" (\"userId\", \"noteId\", \"choice\") `);";
        let s = one(js, false);
        let t = s.table("poll_vote").unwrap();
        assert!(t.col("noteId").unwrap().quoted);
        assert_eq!(t.uniques[0].cols, vec!["userId", "noteId", "choice"]);
    }

    #[test]
    fn partial_unique_index_keeps_its_predicate() {
        let s = one(
            "CREATE TABLE r (id int primary key, form_id int, user_id int, is_deleted boolean, state int);\nCREATE UNIQUE INDEX ix ON r (form_id, user_id) WHERE NOT is_deleted AND state NOT IN (3, 4);",
            true,
        );
        let t = s.table("r").unwrap();
        assert_eq!(
            t.uniques[0].pred.as_deref(),
            Some("NOT is_deleted AND state NOT IN (3, 4)")
        );
    }

    #[test]
    fn drops_renames_and_schemas() {
        let s = one(
            "CREATE TABLE a.t (x int); ALTER TABLE a.t RENAME COLUMN x TO y; CREATE TABLE gone (z int); DROP TABLE IF EXISTS gone;",
            true,
        );
        assert!(s.table("gone").is_none());
        let t = s.table("a.t").unwrap();
        assert_eq!(t.schema.as_deref(), Some("a"));
        assert!(t.col("y").is_some());
    }
}
