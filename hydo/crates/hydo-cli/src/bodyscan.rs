//! Milestone 493 (tentative number): the fields of a route's JSON body, read from the code that
//! validates it, and a body that fills them in. Two common forms are read:
//!
//! - a NestJS handler's `@Body() dto: SomeDto` class, with its class-validator decorators
//!   (`@IsEmail()`, `@IsUUID()`, `@IsOptional()`, `@MinLength(8)`, `@Matches(...)`), its base
//!   class (`extends Base`, `PartialType(Base)`, `OmitType(Base, [...])`, `PickType(...)`);
//! - a zod object that a handler parses (`z.object({ name: z.string(), ... })`), in the route's
//!   file or in a file that it imports: Next.js's route files and other TypeScript servers.
//!
//! An OpenAPI request schema gives the same fields ([`from_schema`]). The values are test values
//! only: the item's `{v}` in an item's body, and `hydo-drive`'s own name, address and password
//! in a first user's or a sign-in's body.

use regex::Regex;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// What a field holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Str,
    Email,
    Uuid,
    Url,
    Num,
    Bool,
    /// An enumeration with its literal values (empty when the code names them by constants).
    Enum(Vec<String>),
    /// Milestone 496 (tentative number): an object with its own fields, read from an OpenAPI
    /// schema (Metabase's setup body nests the user and the site's settings).
    Object(Vec<Field>),
    /// An array or a type that the reader does not know.
    Other,
    /// Milestone 503 (tentative number): a field that must be in the body and may be `null`
    /// (`platformId: string | null` under `@ValidateIf((_, v) => v !== null)`: a missing one
    /// fails `@IsString()`, and `null` passes).
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    pub required: bool,
    pub min_len: usize,
}

/// The name of the user that `hydo onboard --auto` makes as an app's first user, its address and
/// its password: test values, never a person's. Milestone 505 (tentative number): the user's name
/// has letters only, because some sign-ups refuse a dash (Pingvin Share's `POST /api/auth/signUp`
/// answers 400 "Username can only contain letters, numbers, dots and underscores"), as Milestone
/// 503's commented administrator `hydodrive` does. A plan written before keeps its own lines.
pub const FIRST_USER: &str = "hydodrive";
pub const FIRST_EMAIL: &str = "hydo-drive@example.com";
pub const FIRST_PASSWORD: &str = "Hydo-drive-pass-1";

fn read(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > 2_000_000 {
        return None;
    }
    std::fs::read_to_string(p).ok()
}

/// The text between the brace or bracket at `open` and its match.
fn balanced(t: &str, open: usize) -> Option<&str> {
    let b = t.as_bytes();
    let (o, c) = match b.get(open)? {
        b'{' => (b'{', b'}'),
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        _ => return None,
    };
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = open;
    while i < b.len() {
        let x = b[i];
        if let Some(q) = quote {
            if x == b'\\' {
                i += 2;
                continue;
            }
            if x == q {
                quote = None;
            }
        } else if x == b'\'' || x == b'"' || x == b'`' {
            quote = Some(x);
        } else if x == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(&t[open + 1..i]);
            }
        }
        i += 1;
    }
    None
}

/// [`balanced`] for Rust: only `"` opens a string, because `'` starts a lifetime too.
fn balanced_rs(t: &str, open: usize) -> Option<&str> {
    let b = t.as_bytes();
    let (o, c) = match b.get(open)? {
        b'{' => (b'{', b'}'),
        b'(' => (b'(', b')'),
        _ => return None,
    };
    let (mut depth, mut i, mut quote) = (0i32, open, false);
    while i < b.len() {
        let x = b[i];
        if quote {
            if x == b'\\' {
                i += 2;
                continue;
            }
            quote = x != b'"';
        } else if x == b'"' {
            quote = true;
        } else if x == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(&t[open + 1..i]);
            }
        }
        i += 1;
    }
    None
}

/// The entries of an object literal or an argument list at its top level, split at commas.
fn top_level(t: &str) -> Vec<&str> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let (mut depth, mut start, mut i) = (0i32, 0usize, 0usize);
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let x = b[i];
        if let Some(q) = quote {
            if x == b'\\' {
                i += 2;
                continue;
            }
            if x == q {
                quote = None;
            }
        } else if x == b'\'' || x == b'"' || x == b'`' {
            quote = Some(x);
        } else if x == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if b"({[".contains(&x) {
            depth += 1;
        } else if b")}]".contains(&x) {
            depth -= 1;
        } else if x == b',' && depth == 0 {
            out.push(&t[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    out.push(&t[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// A quoted string literal's text (`'a'` or `"a"`).
fn literal(x: &str) -> Option<String> {
    let x = x.trim();
    let quoted = x.len() >= 2 && (x.starts_with('\'') || x.starts_with('"'));
    quoted.then(|| x[1..x.len() - 1].to_string())
}

/// The file that `import { name } from '<spec>'` of `file` names (a relative path, or `@/x` and
/// `~/x` for `src/x`), with its text.
fn imported(top: &Path, file: &Path, text: &str, name: &str) -> Option<(PathBuf, String)> {
    let re = Regex::new(r#"import\s*(?:type\s*)?\{([^}]*)\}\s*from\s*['"]([^'"]+)['"]"#).ok()?;
    let spec = re.captures_iter(text).find_map(|c| {
        let names = c.get(1)?.as_str();
        names
            .split(',')
            .map(|n| n.trim().rsplit(" as ").next().unwrap_or("").trim())
            .any(|n| n == name)
            .then(|| c.get(2).map(|m| m.as_str().to_string()))
            .flatten()
    })?;
    let dir = file.parent().unwrap_or(top);
    let bases: Vec<PathBuf> = if spec.starts_with('.') {
        vec![dir.join(&spec)]
    } else if let Some(r) = spec.strip_prefix("@/").or_else(|| spec.strip_prefix("~/")) {
        vec![top.join("src").join(r), top.join(r)]
    } else {
        return None;
    };
    for b in bases {
        for ext in ["", ".ts", ".tsx", ".js", "/index.ts", "/index.js"] {
            let p = PathBuf::from(format!("{}{ext}", b.display()));
            if let Some(t) = read(&p) {
                return Some((p, t));
            }
        }
    }
    None
}

/// A TypeScript file of the repository that defines `pat` (a class or a constant), for a name
/// that no relative import names (a path alias of the project's own).
fn defined_somewhere(top: &Path, pat: &Regex) -> Option<(PathBuf, String)> {
    let mut stack = vec![(top.to_path_buf(), 0usize)];
    let mut seen = 0;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut ents: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        ents.sort();
        for p in ents {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() {
                if depth < 10
                    && !n.starts_with('.')
                    && !matches!(n, "node_modules" | "dist" | "build" | "target" | "vendor")
                {
                    stack.push((p, depth + 1));
                }
            } else if n.ends_with(".ts") && !n.ends_with(".d.ts") && !n.contains(".spec.") {
                seen += 1;
                if seen > 20_000 {
                    return None;
                }
                if let Some(t) = read(&p) {
                    if pat.is_match(&t) {
                        return Some((p, t));
                    }
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------- NestJS's classes

/// The fields of a NestJS handler's body: the route's decorator at `line` (1-based) of `file`,
/// the method's `@Body() x: Dto` parameter, and the class `Dto`.
pub fn nest_body(top: &Path, file: &str, line: usize) -> Option<Vec<Field>> {
    let path = top.join(file);
    let text = read(&path)?;
    let lines: Vec<&str> = text.lines().collect();
    let re = Regex::new(r"@Body\(\s*\)\s*(?:\w+)\s*:\s*([A-Z]\w*)").ok()?;
    for (k, l) in lines
        .iter()
        .enumerate()
        .skip(line.saturating_sub(1))
        .take(30)
    {
        // another route's decorator ends this handler's parameters
        if k >= line && is_route_decorator(l) {
            break;
        }
        if let Some(c) = re.captures(l) {
            let ty = c.get(1)?.as_str();
            return class_fields(top, &path, &text, ty, 0);
        }
    }
    None
}

fn is_route_decorator(l: &str) -> bool {
    let t = l.trim_start();
    ["@Post(", "@Get(", "@Put(", "@Patch(", "@Delete("]
        .iter()
        .any(|d| t.starts_with(d))
}

fn class_fields(
    top: &Path,
    file: &Path,
    text: &str,
    name: &str,
    depth: usize,
) -> Option<Vec<Field>> {
    if depth > 4 {
        return None;
    }
    let pat = Regex::new(&format!(r"\bclass\s+{}\b", regex::escape(name))).ok()?;
    let (file, text) = if pat.is_match(text) {
        (file.to_path_buf(), text.to_string())
    } else {
        imported(top, file, text, name).or_else(|| defined_somewhere(top, &pat))?
    };
    let m = pat.find(&text)?;
    let open = m.end() + text[m.end()..].find('{')?;
    let head = &text[m.end()..open];
    let body = balanced(&text, open)?;
    let mut fields: Vec<Field> = Vec::new();
    // the base class's fields first; the class's own fields replace them
    if let Some(ext) = head.split("extends").nth(1) {
        let ext = ext.split("implements").next().unwrap_or("").trim();
        let call =
            Regex::new(r"^(PartialType|OmitType|PickType|IntersectionType)\s*\(\s*(\w+)").ok()?;
        let quoted = |s: &str| -> Vec<String> {
            Regex::new(r#"['"](\w+)['"]"#)
                .map(|q| q.captures_iter(s).map(|c| c[1].to_string()).collect())
                .unwrap_or_default()
        };
        if let Some(c) = call.captures(ext) {
            let base = class_fields(top, &file, &text, &c[2], depth + 1).unwrap_or_default();
            let list = quoted(ext);
            for mut f in base {
                match &c[1] {
                    "PartialType" => f.required = false,
                    "OmitType" if list.contains(&f.name) => continue,
                    "PickType" if !list.contains(&f.name) => continue,
                    _ => {}
                }
                fields.push(f);
            }
        } else if let Some(b) = ext.split(|c: char| !c.is_alphanumeric() && c != '_').next() {
            if !b.is_empty() {
                fields.extend(class_fields(top, &file, &text, b, depth + 1).unwrap_or_default());
            }
        }
    }
    let prop = Regex::new(r"^\s*(?:public\s+|readonly\s+)*([A-Za-z_]\w*)\s*([?!])?\s*:\s*([^;=]+)")
        .ok()?;
    let mut decorators = String::new();
    let mut open_parens = 0i32;
    for l in body.lines() {
        let t = l.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        if t.starts_with('@') || open_parens > 0 {
            decorators.push_str(t);
            decorators.push(' ');
            open_parens += t.matches('(').count() as i32 - t.matches(')').count() as i32;
            continue;
        }
        let Some(c) = prop.captures(l) else {
            if !t.is_empty() {
                decorators.clear();
            }
            continue;
        };
        let (name, mark, ty) = (&c[1], c.get(2).map(|m| m.as_str()), c[3].trim());
        let d = std::mem::take(&mut decorators);
        let has = |x: &str| d.contains(&format!("@{x}("));
        // Milestone 503 (tentative number): a nullable field that the validator checks unless
        // it is null (Ghostfolio's account's `platformId`)
        let nullable = has("ValidateIf")
            && mark != Some("?")
            && !has("IsOptional")
            && ty.split('|').any(|t| t.trim() == "null");
        let kind = if nullable {
            Kind::Null
        } else if has("IsCurrencyCode") || has("IsCurrency") || has("IsISO4217CurrencyCode") {
            // Milestone 503 (tentative number): a currency's code (Ghostfolio's account)
            Kind::Enum(vec!["USD".into()])
        } else if has("IsEmail") {
            Kind::Email
        } else if has("IsUUID") {
            Kind::Uuid
        } else if has("IsUrl") || has("IsURL") {
            Kind::Url
        } else if has("IsInt") || has("IsNumber") || has("IsPositive") || ty == "number" {
            Kind::Num
        } else if has("IsBoolean") || ty == "boolean" {
            Kind::Bool
        } else if has("IsIn") || has("IsEnum") {
            let lits = d
                .split("@IsIn(")
                .nth(1)
                .and_then(|r| r.find('[').and_then(|k| balanced(r, k)))
                .map(|inner| top_level(inner).iter().filter_map(|v| literal(v)).collect())
                .unwrap_or_default();
            Kind::Enum(lits)
        } else if ty == "string"
            || ty.contains("string")
                && ty
                    .split('|')
                    .map(str::trim)
                    .all(|t| matches!(t, "string" | "null" | "undefined"))
        {
            // Milestone 496 (tentative number): a union with another type (`string | object`,
            // Docmost's page content in the format that another field names) is no plain text
            Kind::Str
        } else {
            Kind::Other
        };
        let min_len = d
            .split("@MinLength(")
            .nth(1)
            .and_then(|r| r.split(')').next())
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0);
        let required = nullable || mark != Some("?") && !has("IsOptional") && !has("ValidateIf");
        fields.retain(|f| f.name != name);
        fields.push(Field {
            name: name.to_string(),
            kind,
            required,
            min_len,
        });
    }
    Some(fields)
}

// ---------------------------------------------------------------- zod objects

/// The fields of the zod object that the handler at `line` (1-based) of `file` parses: one
/// that the handler writes in place, or one that it names (`parseRequest(request, schema)`,
/// `schema.parse(...)`, `schema.safeParse(...)`), defined in the file or in a file that it
/// imports.
pub fn zod_body(top: &Path, file: &str, line: usize) -> Option<Vec<Field>> {
    let path = top.join(file);
    let text = read(&path)?;
    let start: usize = text
        .lines()
        .take(line.saturating_sub(1))
        .map(|l| l.len() + 1)
        .sum();
    let start = start.min(text.len());
    // the handler: up to the next export at the start of a line
    let from = (start + 1).min(text.len());
    let end = text[from..]
        .find("\nexport ")
        .map(|k| from + k)
        .unwrap_or(text.len());
    let handler = &text[start..end];
    if let Some(fields) = zod_object_at(handler) {
        return Some(fields);
    }
    let named = Regex::new(
        r"(?:parseRequest\s*\(\s*\w+\s*,\s*|validate\w*\s*\(\s*(?:\w+\s*,\s*)?)([A-Za-z_]\w*)|([A-Za-z_]\w*)\s*\.\s*(?:safeParse|parse|parseAsync|safeParseAsync)\s*\(",
    )
    .ok()?;
    let name = named.captures_iter(handler).find_map(|c| {
        let n = c.get(1).or(c.get(2))?.as_str();
        (!matches!(
            n,
            "z" | "JSON" | "request" | "req" | "body" | "Number" | "URL"
        ))
        .then(|| n.to_string())
    })?;
    let def = Regex::new(&format!(
        r"\b(?:const|let)\s+{}\b[^=]*=",
        regex::escape(&name)
    ))
    .ok()?;
    let (_, t) = if def.is_match(&text) {
        (path.clone(), text.clone())
    } else {
        imported(top, &path, &text, &name).or_else(|| defined_somewhere(top, &def))?
    };
    let m = def.find(&t)?;
    zod_object_at(&t[m.end()..])
}

/// The first `z.object({...})` (or `z\n.object(`) of a text, as fields; `None` without one.
fn zod_object_at(t: &str) -> Option<Vec<Field>> {
    let re = Regex::new(r"\bz\s*\.\s*(?:strictObject|looseObject|object)\s*\(\s*\{").ok()?;
    let m = re.find(t)?;
    let inner = balanced(t, m.end() - 1)?;
    let mut out = Vec::new();
    for e in top_level(inner) {
        // comments before an entry are no part of it
        let e: String = e
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let e = e.trim();
        if e.starts_with("...") {
            continue;
        }
        let Some((k, v)) = e.split_once(':') else {
            continue;
        };
        let k = k.trim().trim_matches(['\'', '"']);
        if k.is_empty() || !k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            continue;
        }
        let v: String = v.split_whitespace().collect();
        let kind = if v.starts_with("z.email(") || v.contains(".email(") {
            Kind::Email
        } else if v.starts_with("z.uuid(") || v.contains(".uuid(") || v.starts_with("z.guid(") {
            Kind::Uuid
        } else if v.starts_with("z.url(") || v.contains(".url(") {
            Kind::Url
        } else if v.starts_with("z.string(") {
            Kind::Str
        } else if v.starts_with("z.number(")
            || v.starts_with("z.int(")
            || v.starts_with("z.coerce.number(")
        {
            Kind::Num
        } else if v.starts_with("z.boolean(") || v.starts_with("z.coerce.boolean(") {
            Kind::Bool
        } else if let Some(r) = v.strip_prefix("z.enum(") {
            let lits = r
                .find('[')
                .and_then(|k| balanced(r, k))
                .map(|inner| {
                    top_level(inner)
                        .iter()
                        .filter_map(|x| literal(x))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            // `z.enum([...]).or(...)` and constants: no literal to send
            Kind::Enum(lits)
        } else if let Some(r) = v.strip_prefix("z.literal(") {
            let x = r.split(')').next().unwrap_or("");
            if x.len() >= 2 && (x.starts_with('\'') || x.starts_with('"')) {
                Kind::Enum(vec![x[1..x.len() - 1].to_string()])
            } else {
                Kind::Other
            }
        } else {
            Kind::Other
        };
        let required = !(v.contains(".optional()")
            || v.contains(".nullish()")
            || v.contains(".default(")
            || v.starts_with("z.optional("));
        let min_len = v
            .split(".min(")
            .nth(1)
            .and_then(|r| r.split([')', ',']).next())
            .and_then(|n| n.parse().ok())
            .filter(|_| matches!(kind, Kind::Str))
            .unwrap_or(0);
        out.push(Field {
            name: k.to_string(),
            kind,
            required,
            min_len,
        });
    }
    Some(out)
}

// ---------------------------------------------------------------- an OpenAPI schema

/// The fields of an OpenAPI request schema (already resolved: `resolve` follows a `$ref`).
pub fn from_schema(schema: &Value, resolve: &dyn Fn(&Value) -> Value) -> Vec<Field> {
    schema_fields(schema, resolve, 0)
}

/// The fields of an object schema, nested objects to the depth 3.
fn schema_fields(schema: &Value, resolve: &dyn Fn(&Value) -> Value, depth: usize) -> Vec<Field> {
    let s = resolve(schema);
    let req: Vec<&str> = s
        .get("required")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(props) = s.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    props
        .iter()
        .map(|(k, v)| {
            let v = one_type(&resolve(v), resolve);
            let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
            let fmt = v.get("format").and_then(Value::as_str).unwrap_or("");
            let kind = if let Some(e) = v.get("enum").and_then(Value::as_array) {
                Kind::Enum(
                    e.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect(),
                )
            } else {
                match (ty, fmt) {
                    ("string", "email") => Kind::Email,
                    ("string", "uuid") => Kind::Uuid,
                    ("string", "uri" | "url") => Kind::Url,
                    ("string", _) => Kind::Str,
                    ("integer" | "number", _) => Kind::Num,
                    ("boolean", _) => Kind::Bool,
                    ("object" | "", _) if depth < 3 && v.get("properties").is_some() => {
                        Kind::Object(schema_fields(&v, resolve, depth + 1))
                    }
                    _ => Kind::Other,
                }
            };
            Field {
                name: k.clone(),
                kind,
                required: req.contains(&k.as_str()),
                min_len: v.get("minLength").and_then(Value::as_u64).unwrap_or(0) as usize,
            }
        })
        .collect()
}

/// Milestone 496 (tentative number): one alternative of an `anyOf` or a `oneOf` that is not
/// `null` (OpenAPI 3.1 writes an optional text as `anyOf: [{type: string}, {type: null}]`), and
/// a `type` list's first type that is not `null`; the schema itself otherwise.
fn one_type(v: &Value, resolve: &dyn Fn(&Value) -> Value) -> Value {
    if v.get("type").is_none() {
        for k in ["anyOf", "oneOf"] {
            if let Some(alt) = v.get(k).and_then(Value::as_array) {
                if let Some(x) = alt
                    .iter()
                    .map(resolve)
                    .find(|x| x.get("type").and_then(Value::as_str) != Some("null"))
                {
                    return x;
                }
            }
        }
    }
    if let Some(t) = v.get("type").and_then(Value::as_array) {
        if let Some(first) = t.iter().filter_map(Value::as_str).find(|t| *t != "null") {
            let mut x = v.clone();
            x["type"] = Value::from(first);
            return x;
        }
    }
    v.clone()
}

// ---------------------------------------------------------------- the bodies

fn lower(n: &str) -> String {
    n.to_ascii_lowercase().replace(['_', '-'], "")
}

/// A field that names another item by its id (`spaceId`, `team_id`): the client has no such id.
fn is_reference(n: &str) -> bool {
    let l = lower(n);
    l != "id"
        && (l.ends_with("id") && (n.ends_with("Id") || n.ends_with("_id") || n.ends_with("ID")))
}

pub fn is_password(n: &str) -> bool {
    let l = lower(n);
    l.contains("password") || matches!(l.as_str(), "pass" | "passwd" | "pwd")
}

pub fn is_email(f: &Field) -> bool {
    f.kind == Kind::Email || lower(&f.name).contains("email")
}

/// A field that names a user: its login name. Milestone 550 (tentative number): also a name
/// that ends with `username` (SilverBullet's setup takes `adminUsername`).
pub fn is_user_name(n: &str) -> bool {
    let l = lower(n);
    matches!(
        l.as_str(),
        "username" | "user" | "login" | "loginid" | "identifier" | "account" | "usernameoremail"
    ) || l.ends_with("username")
}

const TEXT_NAMES: &[&str] = &[
    "name",
    "title",
    "description",
    "label",
    "text",
    "content",
    "value",
    "body",
    "message",
];

fn padded(v: &str, min: usize) -> String {
    let mut s = v.to_string();
    while s.len() < min {
        s.push('x');
    }
    s
}

/// An item's body: every required field and the optional text fields (`name`, `title`), with
/// the item's value `{v}` in its text fields, an address or a domain made of it where the name
/// or the check asks for one. `None` when a required field takes another item's id, an
/// enumeration without a literal, an object, or when no field holds `{v}` (the read looks for
/// it).
pub fn item_body(fields: &[Field]) -> Option<String> {
    item_body_with(fields, &[])
}

/// Milestone 496 (tentative number): the required fields that name another item by its id
/// (Docmost's page names its space: `spaceId`), a text or a UUID, at the top of the body.
pub fn references(fields: &[Field]) -> Vec<String> {
    fields
        .iter()
        .filter(|f| f.required && matches!(f.kind, Kind::Str | Kind::Uuid) && is_reference(&f.name))
        .map(|f| f.name.clone())
        .collect()
}

/// [`item_body`], with the reference fields of `refs` (field, the plan's kept name) given that
/// name's value (`{space}`), which a `setup` line of the plan keeps from the item it makes.
pub fn item_body_with(fields: &[Field], refs: &[(String, String)]) -> Option<String> {
    let mut o = Map::new();
    let mut has_v = false;
    for f in fields {
        let l = lower(&f.name);
        let texty = TEXT_NAMES.contains(&l.as_str());
        if !(f.required || texty && f.kind == Kind::Str) {
            continue;
        }
        if let Some((_, var)) = refs.iter().find(|(n, _)| *n == f.name) {
            o.insert(f.name.clone(), Value::from(format!("{{{var}}}")));
            continue;
        }
        let v = match &f.kind {
            _ if is_password(&f.name) => Value::from(FIRST_PASSWORD),
            Kind::Email => Value::from("{v}@example.com"),
            Kind::Str if l.contains("email") => Value::from("{v}@example.com"),
            Kind::Uuid => return None,
            Kind::Str if is_reference(&f.name) => return None,
            Kind::Url => Value::from("https://{v}.example.com"),
            Kind::Null => Value::Null,
            // Milestone 503 (tentative number): a currency's code
            Kind::Str if l == "currency" || l == "currencycode" => Value::from("USD"),
            Kind::Str
                if matches!(
                    l.as_str(),
                    "url" | "uri" | "link" | "website" | "homepage" | "href"
                ) =>
            {
                Value::from("https://{v}.example.com")
            }
            Kind::Str
                if l.ends_with("domain") || matches!(l.as_str(), "hostname" | "host" | "fqdn") =>
            {
                Value::from("{v}.example.com")
            }
            Kind::Str => {
                has_v = true;
                Value::from(padded("{v}", f.min_len))
            }
            Kind::Num => Value::from(1),
            Kind::Bool => Value::from(false),
            Kind::Enum(v) if !v.is_empty() => Value::from(v[0].clone()),
            Kind::Object(inner) => fixed_object(inner)?,
            Kind::Enum(_) | Kind::Other => return None,
        };
        has_v |= v.as_str().is_some_and(|s| s.contains("{v}"));
        o.insert(f.name.clone(), v);
    }
    has_v.then(|| Value::Object(o).to_string())
}

/// A nested object's required fields with fixed test values: `hydo` in a text, the plan's
/// address in an address, nested objects in turn. `None` for a field whose value the reader
/// does not know (another item's id, a UUID, an enumeration of constants, an array).
fn fixed_object(fields: &[Field]) -> Option<Value> {
    let mut o = Map::new();
    for f in fields.iter().filter(|f| f.required) {
        let v = match &f.kind {
            _ if is_password(&f.name) => Value::from(FIRST_PASSWORD),
            Kind::Uuid => return None,
            Kind::Str if is_reference(&f.name) => return None,
            Kind::Email => Value::from(FIRST_EMAIL),
            Kind::Str if lower(&f.name).contains("email") => Value::from(FIRST_EMAIL),
            Kind::Str | Kind::Url => Value::from(padded("hydo", f.min_len)),
            Kind::Num => Value::from(1),
            Kind::Bool => Value::from(false),
            Kind::Null => Value::Null,
            Kind::Enum(v) if !v.is_empty() => Value::from(v[0].clone()),
            Kind::Object(inner) => fixed_object(inner)?,
            Kind::Enum(_) | Kind::Other => return None,
        };
        o.insert(f.name.clone(), v);
    }
    Some(Value::Object(o))
}

/// Whether a body names its user by a user name, nested objects included (Metabase's setup has
/// only an address: its user signs in with that address).
pub fn names_a_user(fields: &[Field]) -> bool {
    fields.iter().any(|f| match &f.kind {
        Kind::Object(inner) => names_a_user(inner),
        _ => is_user_name(&f.name),
    })
}

/// Whether a body takes an address, nested objects included.
pub fn takes_an_email(fields: &[Field]) -> bool {
    fields.iter().any(|f| match &f.kind {
        Kind::Object(inner) => takes_an_email(inner),
        _ => is_email(f),
    })
}

/// Milestone 496 (tentative number): the required text of a first user's body that holds a
/// token which another request gives (Metabase's setup takes `token`, the `setup-token` of
/// `GET /api/session/properties`), at the top of the body.
pub fn token_field(fields: &[Field]) -> Option<String> {
    fields
        .iter()
        .find(|f| {
            f.required
                && f.kind == Kind::Str
                && !is_password(&f.name)
                && lower(&f.name).contains("token")
        })
        .map(|f| f.name.clone())
}

/// A first user's or a sign-in's body: the required fields and the fields of the account, with
/// `user`, `email` and `pw` where they belong, and `hydo` in another required text. `None` when
/// a required field takes another item's id or a value that the reader does not know, or when
/// the body has no password field. Milestone 496 (tentative number): a nested object (the
/// setup's `user`) gets the same, and its password counts.
pub fn account_body(fields: &[Field], user: &str, email: Option<&str>, pw: &str) -> Option<String> {
    // a sign-in by one field of the user: its name, else its address
    let names_user = names_a_user(fields);
    let (o, has_pw) = account_object(fields, user, email, pw, names_user)?;
    has_pw.then(|| Value::Object(o).to_string())
}

fn account_object(
    fields: &[Field],
    user: &str,
    email: Option<&str>,
    pw: &str,
    names_user: bool,
) -> Option<(Map<String, Value>, bool)> {
    let mut o = Map::new();
    let mut has_pw = false;
    for f in fields {
        let l = lower(&f.name);
        if let Kind::Object(inner) = &f.kind {
            let (x, p) = account_object(inner, user, email, pw, names_user)?;
            if f.required || p {
                has_pw |= p;
                o.insert(f.name.clone(), Value::Object(x));
            }
            continue;
        }
        let account = is_password(&f.name)
            || is_email(f)
            || is_user_name(&f.name)
            || matches!(l.as_str(), "name" | "fullname" | "displayname");
        if !f.required && !account {
            continue;
        }
        let v = if is_password(&f.name) {
            has_pw = true;
            Value::from(pw)
        } else if is_email(f) {
            // a sign-in that takes only an address gets the user's name when that is one
            match (email, names_user) {
                (Some(e), _) => Value::from(e),
                (None, false) if user.contains('@') => Value::from(user),
                (None, false) => Value::from(user),
                (None, true) if f.required => Value::from(format!("{user}@example.com")),
                (None, true) => continue,
            }
        } else if is_user_name(&f.name) || matches!(l.as_str(), "name" | "fullname" | "displayname")
        {
            Value::from(user)
        } else {
            match &f.kind {
                Kind::Uuid => return None,
                Kind::Str if is_reference(&f.name) => return None,
                Kind::Str | Kind::Url => Value::from("hydo"),
                Kind::Email => Value::from(FIRST_EMAIL),
                Kind::Num => Value::from(1),
                Kind::Bool => Value::from(true),
                Kind::Null => Value::Null,
                Kind::Enum(v) if !v.is_empty() => Value::from(v[0].clone()),
                Kind::Object(_) | Kind::Enum(_) | Kind::Other => return None,
            }
        };
        o.insert(f.name.clone(), v);
    }
    Some((o, has_pw))
}

/// Milestone 499 (tentative number): the body fields that an Express-style handler reads from
/// `req.body`: `req.body.a`, `req.body.a.b`, `const { a, b } = req.body`, and `const x =
/// req.body.a` followed by `x.b`. The handler is the route's inline function, or the function
/// that the route names, and one level of the functions of the same file that it calls with
/// `req` (Audiobookshelf's `POST /init` calls `this.initializeServer(req, res)`, which reads
/// `req.body.newRoot.username` and `.password`: its guessed body without `newRoot` stopped the
/// server). A field is optional, as the code says nothing of it, but an object that holds a
/// password is required.
pub fn express_body(top: &Path, file: &str, line: usize) -> Option<Vec<Field>> {
    let text = read(&top.join(file))?;
    let start: usize = text
        .lines()
        .take(line.saturating_sub(1))
        .map(|l| l.len() + 1)
        .sum::<usize>()
        .min(text.len());
    let open = start + text[start..].find('(')?;
    let call = balanced(&text, open)?;
    let args = top_level(call);
    let last = *args.last()?;
    let mut bodies: Vec<&str> = Vec::new();
    if let Some(k) = last
        .find('{')
        .filter(|_| last.contains("=>") || last.contains("function"))
    {
        bodies.push(balanced(last, k)?);
    } else {
        let name = last
            .trim_end_matches(".bind(this)")
            .rsplit('.')
            .next()?
            .trim()
            .to_string();
        bodies.push(function_body(&text, &name)?);
    }
    let calls = Regex::new(r"(?:\bthis\.|\b\w+\.)?\b([A-Za-z_]\w*)\s*\(\s*req\b").ok()?;
    let called: Vec<String> = calls
        .captures_iter(bodies[0])
        .map(|c| c[1].to_string())
        .collect();
    for n in called {
        if let Some(b) = function_body(&text, &n) {
            if !bodies.contains(&b) {
                bodies.push(b);
            }
        }
    }
    let mut fields: Vec<Field> = Vec::new();
    for b in bodies {
        body_reads(b, &mut fields);
    }
    (!fields.is_empty()).then_some(fields)
}

/// The braces of the function `name` of a JavaScript text: a method (`async name(req, res) {`),
/// a function (`function name(`), or an arrow function (`name = async (req, res) => {`).
fn function_body<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let n = regex::escape(name);
    let re = Regex::new(&format!(
        r"(?m)^\s*(?:(?:export\s+)?(?:async\s+)?function\s+{n}\s*\(|(?:static\s+)?(?:async\s+)?{n}\s*\([^)]*\)\s*\{{|(?:const|let|var)?\s*{n}\s*=\s*(?:async\s*)?(?:function\s*)?\()"
    ))
    .ok()?;
    let m = re.find(text)?;
    let k = m.start() + text[m.start()..].find('{')?;
    balanced(text, k)
}

/// The fields that a handler's text reads from `req.body`, added to `out`.
fn body_reads(b: &str, out: &mut Vec<Field>) {
    fn field(name: &str) -> Field {
        let l = lower(name);
        Field {
            name: name.to_string(),
            kind: if l.contains("email") {
                Kind::Email
            } else {
                Kind::Str
            },
            required: false,
            min_len: 0,
        }
    }
    fn add(out: &mut Vec<Field>, top: &str, inner: Option<&str>) {
        let i = match out.iter().position(|f| f.name == top) {
            Some(i) => i,
            None => {
                out.push(field(top));
                out.len() - 1
            }
        };
        let Some(n) = inner else { return };
        if !matches!(out[i].kind, Kind::Object(_)) {
            out[i].kind = Kind::Object(Vec::new());
        }
        if let Kind::Object(v) = &mut out[i].kind {
            if !v.iter().any(|f| f.name == n) {
                v.push(field(n));
            }
        }
        let pw = matches!(&out[i].kind, Kind::Object(v) if v.iter().any(|f| is_password(&f.name)));
        out[i].required |= pw;
    }
    let skip = |n: &str| {
        matches!(
            n,
            "length" | "toString" | "trim" | "map" | "filter" | "forEach" | "includes" | "split"
        )
    };
    if let Ok(re) = Regex::new(r"\breq\.body\.([A-Za-z_]\w*)(?:\??\.([A-Za-z_]\w*))?") {
        for c in re.captures_iter(b) {
            let inner = c.get(2).map(|m| m.as_str()).filter(|n| !skip(n));
            add(out, &c[1], inner);
        }
    }
    if let Ok(re) = Regex::new(r"\b(?:const|let|var)\s*\{([^}]*)\}\s*=\s*req\.body\b") {
        for c in re.captures_iter(b) {
            for part in c[1].split(',') {
                let n = part.split([':', '=']).next().unwrap_or("").trim();
                if !n.is_empty() && n.chars().all(|x| x.is_ascii_alphanumeric() || x == '_') {
                    add(out, n, None);
                }
            }
        }
    }
    if let Ok(re) =
        Regex::new(r"\b(?:const|let|var)\s+([A-Za-z_]\w*)\s*=\s*req\.body\.([A-Za-z_]\w*)\b")
    {
        for c in re.captures_iter(b) {
            let (alias, top) = (c[1].to_string(), c[2].to_string());
            if let Ok(r2) = Regex::new(&format!(r"\b{}\??\.([A-Za-z_]\w*)", regex::escape(&alias)))
            {
                for d in r2.captures_iter(b) {
                    if !skip(&d[1]) {
                        add(out, &top, Some(&d[1]));
                    }
                }
            }
        }
    }
}

/// The fields of a route's body, read from its code: NestJS's `@Body()` class, else a zod object
/// that its handler parses, else (Milestone 499, tentative number) what an Express-style handler
/// reads from `req.body`.
pub fn route_fields(top: &Path, r: &crate::writescan::Route) -> Option<Vec<Field>> {
    let f = match r.source.as_str() {
        "NestJS" => nest_body(top, &r.file, r.line),
        _ => None,
    };
    f.or_else(|| {
        let (file, line) = r.handler_at.clone().unwrap_or((r.file.clone(), r.line));
        let ts = [".ts", ".tsx", ".js", ".mjs"]
            .iter()
            .any(|e| file.ends_with(e));
        ts.then(|| zod_body(top, &file, line)).flatten()
    })
    .or_else(|| {
        let js = [".js", ".mjs", ".cjs", ".ts"]
            .iter()
            .any(|e| r.file.ends_with(e));
        js.then(|| express_body(top, &r.file, r.line)).flatten()
    })
    .or_else(|| {
        r.file
            .ends_with(".py")
            .then(|| marshmallow_body(top, &r.file, r.line))
            .flatten()
    })
    .or_else(|| {
        r.file
            .ends_with(".rs")
            .then(|| serde_body(top, r))
            .flatten()
    })
    .filter(|f| !f.is_empty())
}

// ---------------------------------------------------------------- Rust's serde

/// Milestone 550 (tentative number): the fields of a Rust route's body: the handler's
/// `Json<T>` or `Form<T>` argument (axum, actix-web) names a struct, and `struct T` in a Rust
/// file of the repository declares its fields. A field is optional when it is an `Option` or
/// has `#[serde(default)]`, and its name follows `#[serde(rename = ...)]` and the struct's
/// `rename_all`. SilverBullet's setup wizard `POST /.setup/api/complete` takes `SetupRequest`,
/// whose `adminUsername` and `adminPassword` a guessed body lacked.
pub fn serde_body(top: &Path, r: &crate::writescan::Route) -> Option<Vec<Field>> {
    let name = r.handler.rsplit("::").next()?.trim();
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return None;
    }
    let sig = Regex::new(&format!(
        r"\bfn\s+{}\s*(?:<[^>]*>)?\s*\(",
        regex::escape(name)
    ))
    .ok()?;
    let mut texts: Vec<String> = Vec::new();
    for f in [
        r.handler_at.as_ref().map(|h| h.0.clone()),
        Some(r.file.clone()),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(t) = read(&top.join(&f)) {
            texts.push(t);
        }
    }
    let t = match texts.into_iter().find(|t| sig.is_match(t)) {
        Some(t) => t,
        None => file_defining(top, &sig, ".rs")?.1,
    };
    let at = sig.find(&t)?.end() - 1;
    let args = balanced_rs(&t, at)?;
    let ty = Regex::new(r"\b(?:Json|Form)\s*<\s*([A-Za-z_][\w:]*)\s*>").ok()?;
    let ty = ty.captures(args)?[1].rsplit("::").next()?.to_string();
    serde_struct(top, &ty, &t, 0)
}

/// The fields of `struct name` (in `here`, else a Rust file under `top`), as [`serde_body`]
/// reads them; a field whose type is another struct of the repository has its fields, two
/// levels down at most.
fn serde_struct(top: &Path, name: &str, here: &str, depth: usize) -> Option<Vec<Field>> {
    let decl = Regex::new(&format!(
        r"\bstruct\s+{}\s*(?:<[^>]*>)?\s*\{{",
        regex::escape(name)
    ))
    .ok()?;
    let t = if decl.is_match(here) {
        here.to_string()
    } else {
        file_defining(top, &decl, ".rs")?.1
    };
    let m = decl.find(&t)?;
    // the struct's own attributes: the lines just above it
    let head: Vec<&str> = t[..m.start()]
        .lines()
        .rev()
        .take_while(|l| {
            let l = l.trim();
            l.starts_with("#[") || l.starts_with("///") || l.starts_with("pub") || l.is_empty()
        })
        .collect();
    let rename_all = head.iter().find_map(|l| {
        let c = Regex::new(r#"rename_all\s*=\s*"([^"]+)""#).ok()?;
        c.captures(l).map(|c| c[1].to_string())
    });
    let body = balanced_rs(&t, m.end() - 1)?;
    let field =
        Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?([a-z_][a-z0-9_]*)\s*:\s*(.+?),?\s*$").ok()?;
    let rename = Regex::new(r#"\brename\s*=\s*"([^"]+)""#).ok()?;
    let mut out = Vec::new();
    let mut attrs: Vec<String> = Vec::new();
    for l in body.lines() {
        let x = l.trim();
        if x.starts_with("#[") {
            attrs.push(x.to_string());
            continue;
        }
        if x.starts_with("//") || x.is_empty() {
            continue;
        }
        let Some(c) = field.captures(l) else {
            attrs.clear();
            continue;
        };
        let serde: Vec<&String> = attrs.iter().filter(|a| a.contains("serde")).collect();
        let skip = serde
            .iter()
            .any(|a| a.contains("skip") || a.contains("flatten"));
        let default = serde.iter().any(|a| {
            a.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|w| w == "default")
        });
        let own = serde
            .iter()
            .find_map(|a| rename.captures(a).map(|c| c[1].to_string()));
        attrs.clear();
        if skip {
            continue;
        }
        let rust = c[1].to_string();
        let mut ty = c[2].trim().trim_end_matches(',').trim().to_string();
        let mut optional = default;
        if let Some(inner) = ty.strip_prefix("Option<").and_then(|x| x.strip_suffix('>')) {
            ty = inner.trim().to_string();
            optional = true;
        }
        let last = ty.rsplit("::").next().unwrap_or(&ty).to_string();
        let kind = match last.as_str() {
            "String" | "str" | "&str" | "Cow<'_, str>" => Kind::Str,
            "bool" => Kind::Bool,
            "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize"
            | "f32" | "f64" => Kind::Num,
            "Uuid" => Kind::Uuid,
            n if depth < 2
                && n.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && n.bytes().all(|c| c.is_ascii_alphanumeric()) =>
            {
                match serde_struct(top, n, &t, depth + 1) {
                    Some(f) if !f.is_empty() => Kind::Object(f),
                    _ => Kind::Other,
                }
            }
            _ => Kind::Other,
        };
        out.push(Field {
            name: own.unwrap_or_else(|| serde_rename(&rust, rename_all.as_deref())),
            kind,
            required: !optional,
            min_len: 0,
        });
    }
    Some(out)
}

/// A Rust field's name as serde's `rename_all` spells it.
fn serde_rename(n: &str, all: Option<&str>) -> String {
    let parts: Vec<&str> = n.split('_').filter(|p| !p.is_empty()).collect();
    let cap = |p: &str| {
        let mut c = p.chars();
        c.next()
            .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
            .unwrap_or_default()
    };
    match all {
        Some("camelCase") => parts
            .iter()
            .enumerate()
            .map(|(i, p)| if i == 0 { p.to_string() } else { cap(p) })
            .collect(),
        Some("PascalCase") => parts.iter().map(|p| cap(p)).collect(),
        Some("kebab-case") => parts.join("-"),
        Some("SCREAMING_SNAKE_CASE") => n.to_ascii_uppercase(),
        Some("UPPERCASE") => n.to_ascii_uppercase().replace('_', ""),
        Some("lowercase") => n.replace('_', ""),
        _ => n.to_string(),
    }
}

// ---------------------------------------------------------------- Python's marshmallow

/// Milestone 505 (tentative number): the fields of a Flask route's body that a marshmallow
/// schema validates: a decorator below the route's (`@validate_args(OnboardSchema)`,
/// `@use_args(S)`, `@blp.arguments(S)`) names the class, and the class `S(Schema)` in a Python
/// file of the repository declares `name = fields.String(required=True, ...)`. A marshmallow
/// schema refuses a field that it does not declare (its default `unknown = RAISE`), so a guessed
/// body with an `email` stopped KitchenOwl's `POST /api/onboarding` and `POST /api/auth`.
pub fn marshmallow_body(top: &Path, file: &str, line: usize) -> Option<Vec<Field>> {
    let text = read(&top.join(file))?;
    let lines: Vec<&str> = text.lines().collect();
    let deco = Regex::new(r"^\s*@[\w.]*(?:validate_args|use_args|use_kwargs|arguments|validate_json|input)\(\s*([A-Z]\w*)").ok()?;
    let mut name = None;
    for l in lines.iter().skip(line.saturating_sub(1)).take(8) {
        let t = l.trim_start();
        if t.starts_with("def ") || t.starts_with("async def ") {
            break;
        }
        if let Some(c) = deco.captures(l) {
            name = Some(c[1].to_string());
            break;
        }
    }
    let name = name?;
    let class = Regex::new(&format!(r"(?m)^class\s+{}\s*\(", regex::escape(&name))).ok()?;
    let (_, t) = py_defined_somewhere(top, &class)?;
    let at = class.find(&t)?.start();
    let body: Vec<&str> = t[at..]
        .lines()
        .skip(1)
        .take_while(|l| l.trim().is_empty() || l.starts_with(' ') || l.starts_with('\t'))
        .collect();
    let field = Regex::new(r"^\s{4}(\w+)\s*=\s*(?:ma\.)?fields\.(\w+)\((.*)").ok()?;
    let mut out = Vec::new();
    for l in body {
        let Some(c) = field.captures(l) else { continue };
        let kind = match &c[2] {
            "Email" => Kind::Email,
            "UUID" => Kind::Uuid,
            "Url" | "URL" => Kind::Url,
            "Integer" | "Int" | "Float" | "Decimal" | "Number" => Kind::Num,
            "Boolean" | "Bool" => Kind::Bool,
            "String" | "Str" => Kind::Str,
            _ => Kind::Other,
        };
        out.push(Field {
            name: c[1].to_string(),
            kind,
            required: c[3].contains("required=True"),
            min_len: 0,
        });
    }
    Some(out)
}

/// A Python file of the repository whose text matches `pat`.
fn py_defined_somewhere(top: &Path, pat: &Regex) -> Option<(PathBuf, String)> {
    file_defining(top, pat, ".py")
}

/// The first source file under `top` whose name ends with `ext` and whose text matches `pat`.
fn file_defining(top: &Path, pat: &Regex, ext: &str) -> Option<(PathBuf, String)> {
    let mut stack = vec![(top.to_path_buf(), 0usize)];
    let mut seen = 0;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut ents: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        ents.sort();
        for p in ents {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() {
                if depth < 10
                    && !n.starts_with('.')
                    && !matches!(n, "node_modules" | "dist" | "build" | "venv" | "tests")
                {
                    stack.push((p, depth + 1));
                }
            } else if n.ends_with(ext) {
                seen += 1;
                if seen > 20_000 {
                    return None;
                }
                if let Some(t) = read(&p) {
                    if pat.is_match(&t) {
                        return Some((p, t));
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "hydo-bodyscan-{}-{}",
            std::process::id(),
            files.len()
        ));
        let _ = std::fs::remove_dir_all(&d);
        for (p, t) in files {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        d
    }

    /// Milestone 499 (tentative number): Audiobookshelf's `POST /init` (an inline handler that
    /// calls a method of the same file with `req`), a named handler with destructuring, and a
    /// route whose handler reads nothing from the body.
    #[test]
    fn an_express_handler_reads_req_body() {
        let d = tree(&[(
            "server/Server.js",
            "class Server {\n  init(router) {\n    router.post('/init', (req, res) => {\n      if (Database.hasRootUser) {\n        Logger.error(`[Server] already ${x}`)\n        return res.sendStatus(500)\n      }\n      this.initializeServer(req, res)\n    })\n    router.post('/items', this.createItem.bind(this))\n    router.post('/ping', (req, res) => res.send('ok'))\n  }\n\n  async initializeServer(req, res) {\n    const newRoot = req.body.newRoot\n    const rootUsername = newRoot.username || 'root'\n    const rootPash = newRoot.password ? await hash(newRoot.password) : ''\n    res.sendStatus(200)\n  }\n\n  async createItem(req, res) {\n    const { title, description: d = '' } = req.body\n    if (!req.body.email?.length) return res.sendStatus(400)\n  }\n}\n",
        )]);
        let f = express_body(&d, "server/Server.js", 3).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "newRoot");
        assert!(f[0].required);
        assert_eq!(
            account_body(&f, FIRST_USER, Some(FIRST_EMAIL), FIRST_PASSWORD).unwrap(),
            r#"{"newRoot":{"username":"hydodrive","password":"Hydo-drive-pass-1"}}"#
        );
        let g = express_body(&d, "server/Server.js", 10).unwrap();
        let names: Vec<&str> = g.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["email", "title", "description"]);
        assert_eq!(g[0].kind, Kind::Email);
        assert!(express_body(&d, "server/Server.js", 11).is_none());
    }

    #[test]
    fn a_nest_dto_with_its_base_class() {
        let d = tree(&[
            (
                "src/auth/auth.controller.ts",
                "import { CreateAdminUserDto } from './dto/create-admin-user.dto';\n@Controller('auth')\nexport class AuthController {\n  @HttpCode(HttpStatus.OK)\n  @Post('setup')\n  async setup(\n    @Res({ passthrough: true }) res: FastifyReply,\n    @Body() dto: CreateAdminUserDto,\n  ) {}\n}\n",
            ),
            (
                "src/auth/dto/create-admin-user.dto.ts",
                "import { CreateUserDto } from './create-user.dto';\nexport class CreateAdminUserDto extends CreateUserDto {\n  @IsNotEmpty()\n  @MinLength(1)\n  name: string;\n\n  @IsOptional()\n  @IsString()\n  workspaceName: string;\n}\n",
            ),
            (
                "src/auth/dto/create-user.dto.ts",
                "export class CreateUserDto {\n  @IsOptional()\n  name: string;\n\n  @IsNotEmpty()\n  @IsEmail()\n  email: string;\n\n  @IsNotEmpty()\n  @MinLength(8)\n  @Matches(/^[a-z]+$/, {\n    message: 'x',\n  })\n  password: string;\n}\n",
            ),
        ]);
        let f = nest_body(&d, "src/auth/auth.controller.ts", 5).unwrap();
        let names: Vec<(&str, bool)> = f.iter().map(|f| (f.name.as_str(), f.required)).collect();
        assert_eq!(
            names,
            vec![
                ("email", true),
                ("password", true),
                ("name", true),
                ("workspaceName", false)
            ]
        );
        assert_eq!(f[0].kind, Kind::Email);
        assert_eq!(f[1].min_len, 8);
        assert_eq!(
            account_body(&f, FIRST_USER, Some(FIRST_EMAIL), FIRST_PASSWORD).unwrap(),
            r#"{"email":"hydo-drive@example.com","password":"Hydo-drive-pass-1","name":"hydodrive"}"#
        );
        // an item's body: a reference to another item cannot be filled in
        let space = vec![
            Field {
                name: "name".into(),
                kind: Kind::Str,
                required: true,
                min_len: 2,
            },
            Field {
                name: "slug".into(),
                kind: Kind::Str,
                required: true,
                min_len: 2,
            },
            Field {
                name: "description".into(),
                kind: Kind::Str,
                required: false,
                min_len: 0,
            },
        ];
        assert_eq!(
            item_body(&space).unwrap(),
            r#"{"name":"{v}","slug":"{v}","description":"{v}"}"#
        );
        let page = vec![
            Field {
                name: "title".into(),
                kind: Kind::Str,
                required: false,
                min_len: 0,
            },
            Field {
                name: "spaceId".into(),
                kind: Kind::Uuid,
                required: true,
                min_len: 0,
            },
        ];
        assert_eq!(item_body(&page), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_zod_object_that_a_route_parses() {
        let d = tree(&[
            (
                "src/app/api/websites/route.ts",
                "import { z } from 'zod';\nimport { createWebsiteRequestSchema } from './request-schema';\n\nexport async function GET(request: Request) {\n  const { query } = await parseRequest(request, listSchema);\n}\n\nexport async function POST(request: Request) {\n  const { auth, body, error } = await parseRequest(request, createWebsiteRequestSchema);\n}\n",
            ),
            (
                "src/app/api/websites/request-schema.ts",
                "import { z } from 'zod';\nexport const createWebsiteRequestSchema = z\n  .object({\n    name: z.string().trim().min(1).max(100),\n    domain: z.string().trim().regex(DOMAIN_REGEX).max(500),\n    shareId: z.string().max(50).nullable().optional(),\n    teamId: z.uuid().nullable().optional(),\n  })\n  .meta({ id: 'CreateWebsiteRequest' });\n",
            ),
            (
                "src/app/api/auth/login/route.ts",
                "export async function POST(request: Request) {\n  const schema = z.object({\n    username: z.string(),\n    password: z.string(),\n  });\n  const { body } = await parseRequest(request, schema, { skipAuth: true });\n}\n",
            ),
            (
                "src/app/api/boards/route.ts",
                "export async function POST(request: Request) {\n  const schema = z.object({\n    type: z.enum([BOARD_TYPES.mixed]).or(z.literal('open')),\n    name: z.string().max(100),\n  });\n}\n",
            ),
        ]);
        let f = zod_body(&d, "src/app/api/websites/route.ts", 8).unwrap();
        assert_eq!(
            item_body(&f).unwrap(),
            r#"{"name":"{v}","domain":"{v}.example.com"}"#
        );
        let login = zod_body(&d, "src/app/api/auth/login/route.ts", 1).unwrap();
        assert_eq!(
            account_body(&login, "admin", None, "pw").unwrap(),
            r#"{"username":"admin","password":"pw"}"#
        );
        // an enumeration of constants has no literal to send
        let boards = zod_body(&d, "src/app/api/boards/route.ts", 1).unwrap();
        assert_eq!(boards[0].kind, Kind::Enum(vec![]));
        assert_eq!(item_body(&boards), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
