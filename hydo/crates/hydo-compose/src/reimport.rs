//! Milestone 483: a second import keeps the person's edits of `hydo.yaml`.
//!
//! `hydo compose` (and `hydo k8s`) keeps a copy of the manifest it wrote last, the record
//! `.<name>.generated` beside the manifest. A later import is a three-way merge of the record
//! (what the import wrote then), the manifest as it is now (the person's edits) and the new
//! import:
//!
//! - a key that only the person changed, added or deleted keeps the person's version;
//! - a key that only the import changed, added or removed takes the import's version;
//! - a key that both changed is a conflict, written with both versions between `<<<<<<<`,
//!   `=======` and `>>>>>>>` lines, as git writes one, so that neither version is lost.
//!
//! The merge works on the text, so the comments and the layout of both sides stay. The text is
//! cut into entries by indentation: the keys of a mapping, and the items of a sequence, which
//! are matched by their `name:`, `id:` or `dst:` value (services, checks, mounts), else by
//! their text. A comment block belongs to the entry below it. A value that both sides changed
//! is merged line by line when the changes touch different lines (an `/etc/hosts` text with a
//! line from each side), and a flow list (`[a, b]`) as a set.
//!
//! Placeholders: when the import's old and new values both hold `TODO`, the import has nothing
//! new to say, so the person's version stays without a conflict (a `description:`, the
//! numbered-steps `workload.run` or the `TODO` invariant that the person replaced or deleted).

/// What the merge did, for the lines `hydo compose` prints.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    /// The person's edits kept: (what, path), what = "changed", "added" or "deleted".
    pub kept: Vec<(String, String)>,
    /// The import's changes taken: (what, path), what = "changed", "added" or "removed".
    pub applied: Vec<(String, String)>,
    /// The conflicts: (path, why).
    pub conflicts: Vec<(String, String)>,
    /// Places where the person's comments were kept over the import's new comments.
    pub comments_kept: usize,
}

/// The labels of a conflict's two sides.
#[derive(Debug, Clone)]
pub struct Labels {
    pub ours: String,
    pub theirs: String,
}

/// Merge `ours` (the manifest now) with `theirs` (the new import), given `base` (the record of
/// the last import). Returns the merged text and the report.
pub fn merge(base: &str, ours: &str, theirs: &str, labels: &Labels) -> (String, Report) {
    let mut m = Merger {
        rep: Report::default(),
        labels: labels.clone(),
    };
    let b = lines(base);
    let o = lines(ours);
    let t = lines(theirs);
    // the comment block at the top of the file is the file's, not its first key's
    let head = |x: &[String]| x.iter().position(|l| is_content(l)).unwrap_or(x.len());
    let (hb, ho, ht) = (head(&b), head(&o), head(&t));
    let mut out = m.comments(&b[..hb], &o[..ho], &t[..ht]);
    match m.block(&b[hb..], &o[ho..], &t[ht..], false, "") {
        Some(x) => out.extend(x),
        None => {
            out = m.atomic(&b, &o, &t, "the whole file", false);
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    (text, m.rep)
}

/// Whether a text holds a merge's conflict markers at the start of a line.
pub fn has_conflict_markers(text: &str) -> bool {
    text.lines()
        .any(|l| l.starts_with("<<<<<<< ") || l == "<<<<<<<")
}

fn lines(s: &str) -> Vec<String> {
    let s = s.strip_suffix('\n').unwrap_or(s);
    if s.is_empty() {
        return Vec::new();
    }
    s.split('\n')
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect()
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

fn is_content(l: &str) -> bool {
    let t = l.trim();
    !t.is_empty() && !t.starts_with('#')
}

fn is_item(l: &str) -> bool {
    let t = l.trim_start();
    t == "-" || t.starts_with("- ")
}

fn same(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.trim_end() == y.trim_end())
}

fn placeholder(x: &[String]) -> bool {
    x.iter().any(|l| l.contains("TODO"))
}

/// One entry of a block: its comment lines above, and its own lines (the first is the key's
/// line or the item's `- ` line).
#[derive(Debug, Clone)]
struct Ent {
    key: String,
    lead: Vec<String>,
    body: Vec<String>,
}

impl Ent {
    fn all(&self) -> Vec<String> {
        let mut v = self.lead.clone();
        v.extend(self.body.iter().cloned());
        v
    }
}

#[derive(Debug, Clone, Default)]
struct Blk {
    ents: Vec<Ent>,
    tail: Vec<String>,
}

/// A mapping key's line: (the key, whether the value is empty, so that lines below may hold it).
fn map_key(l: &str) -> Option<(String, bool)> {
    let t = l.trim_start();
    if t.starts_with('-') && is_item(l) {
        return None;
    }
    let (key, rest) = if let Some(q) = t.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let end = t[1..].find(q)? + 1;
        let rest = t[end + 1..].strip_prefix(':')?;
        (t[..=end].to_string(), rest)
    } else {
        let mut at = None;
        let b = t.as_bytes();
        for i in 0..b.len() {
            if b[i] == b':' && (i + 1 == b.len() || b[i + 1] == b' ') {
                at = Some(i);
                break;
            }
            if b[i] == b'#' && i > 0 && b[i - 1] == b' ' {
                return None;
            }
        }
        let i = at?;
        (t[..i].trim_end().to_string(), &t[i + 1..])
    };
    if key.is_empty() || key.starts_with('{') || key.starts_with('[') {
        return None;
    }
    let r = rest.trim();
    Some((key, r.is_empty() || r.starts_with('#')))
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    let v = match v.find(" #") {
        Some(i) => v[..i].trim_end(),
        None => v,
    };
    v.trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// The lines of an item as a mapping: its `- ` replaced by spaces. None for an item that is not
/// a block mapping (a scalar or a flow item).
fn item_as_map(body: &[String]) -> Option<Vec<String>> {
    let first = body.first()?;
    let n = indent(first);
    let after = &first[n..];
    let rest = after.strip_prefix('-')?;
    let sp = rest.len() - rest.trim_start_matches(' ').len();
    if sp == 0 || rest.trim().is_empty() {
        return None;
    }
    map_key(rest.trim_start())?;
    let mut v = body.to_vec();
    v[0] = format!(
        "{}{}{}",
        " ".repeat(n + 1),
        " ".repeat(sp),
        rest.trim_start()
    );
    Some(v)
}

/// Put the `- ` back on the first content line of an item merged as a mapping: at the column
/// where it stood. None when that line is not indented enough or is a conflict marker.
fn item_from_map(lines: Vec<String>, col: usize) -> Option<Vec<String>> {
    let mut v = lines;
    let i = v
        .iter()
        .position(|l| is_content(l) || l.starts_with("<<<<<<<"))?;
    let l = &v[i];
    if l.starts_with("<<<<<<<") || indent(l) < col + 2 {
        return None;
    }
    v[i] = format!("{}-{}", &l[..col], &l[col + 1..]);
    Some(v)
}

/// The identity of a sequence item: `name=`, `id=` or `dst=` of a mapping item, else its text.
fn item_key(body: &[String]) -> String {
    if let Some(m) = item_as_map(body) {
        if let Some(b) = split(&m, false) {
            for want in ["name", "id", "dst"] {
                for e in &b.ents {
                    if e.key == want && e.body.len() == 1 {
                        let l = e.body[0].trim_start();
                        let v = unquote(&l[want.len() + 1..]);
                        if !v.is_empty() {
                            return format!("{want}={v}");
                        }
                    }
                }
            }
        }
    }
    if body.len() == 1 {
        let t = body[0].trim_start().trim_start_matches('-').trim();
        if t.starts_with('{') && t.ends_with('}') {
            for want in ["name", "id", "dst"] {
                for part in t[1..t.len() - 1].split(',') {
                    if let Some((k, v)) = part.split_once(':') {
                        if k.trim() == want {
                            let v = unquote(v);
                            if !v.is_empty() {
                                return format!("{want}={v}");
                            }
                        }
                    }
                }
            }
        }
    }
    let t: Vec<&str> = body.iter().map(|l| l.trim()).collect();
    format!("text={}", t.join("\n"))
}

/// Cut a block (the lines of one mapping or one sequence) into its entries. None when the
/// lines do not have that shape, or when two entries have the same key.
fn split(lines: &[String], seq: bool) -> Option<Blk> {
    let first = lines.iter().position(|l| is_content(l))?;
    let n = indent(&lines[first]);
    if seq != is_item(&lines[first]) {
        return None;
    }
    // the start of every entry
    let mut starts = Vec::new();
    for (i, l) in lines.iter().enumerate().skip(first) {
        if !is_content(l) {
            continue;
        }
        let d = indent(l);
        if d < n {
            return None;
        }
        if d == n {
            if seq {
                if !is_item(l) {
                    return None;
                }
                starts.push(i);
            } else if !is_item(l) {
                starts.push(i);
            }
        }
    }
    // the comment block above each start belongs to that entry
    let lead_from = |s: usize, floor: usize| {
        let mut j = s;
        while j > floor {
            let l = &lines[j - 1];
            if l.trim().is_empty() || (!is_content(l) && indent(l) <= n) {
                j -= 1;
            } else {
                break;
            }
        }
        j
    };
    let mut blk = Blk::default();
    let mut seen = std::collections::HashSet::new();
    for (k, &s) in starts.iter().enumerate() {
        let lead_start = if k == 0 {
            0
        } else {
            lead_from(s, starts[k - 1] + 1)
        };
        let end = if k + 1 < starts.len() {
            lead_from(starts[k + 1], s + 1)
        } else {
            lead_from(lines.len(), s + 1)
        };
        let body: Vec<String> = lines[s..end].to_vec();
        let key = if seq {
            item_key(&body)
        } else {
            map_key(&lines[s])?.0
        };
        if !seen.insert(key.clone()) {
            return None;
        }
        blk.ents.push(Ent {
            key,
            lead: lines[lead_start..s].to_vec(),
            body,
        });
        if k + 1 == starts.len() {
            blk.tail = lines[end..].to_vec();
        }
    }
    Some(blk)
}

/// Whether an entry's lines hold a block below its first line: Some(true) a sequence, Some(false)
/// a mapping.
fn kids(body: &[String], item: bool) -> Option<bool> {
    if item {
        return item_as_map(body).map(|_| false);
    }
    let (_, empty) = map_key(body.first()?)?;
    if !empty {
        return None;
    }
    let l = body[1..].iter().find(|l| is_content(l))?;
    Some(is_item(l))
}

/// A path's next part: `.key` for a mapping, `[name]` for an item.
fn sub(path: &str, key: &str, item: bool) -> String {
    if item {
        let k = key.split_once('=').map(|x| x.1).unwrap_or(key);
        let k = k.lines().next().unwrap_or("");
        let k: String = if k.chars().count() > 48 {
            k.chars().take(45).collect::<String>() + "..."
        } else {
            k.to_string()
        };
        format!("{path}[{k}]")
    } else if key.contains('/') || key.contains('.') {
        format!("{path}[{key}]")
    } else if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

/// A flow list's line: (the text before `[`, the items, the text after `]`).
fn flow_list(l: &str) -> Option<(String, Vec<String>, String)> {
    let a = l.find('[')?;
    let b = l.rfind(']')?;
    if b < a {
        return None;
    }
    let inner = &l[a + 1..b];
    if inner.contains(['[', ']', '{', '}', '"', '\'']) {
        return None;
    }
    let after = &l[b + 1..];
    if !(after.trim().is_empty() || after.trim_start().starts_with('#')) {
        return None;
    }
    let items = inner
        .split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect();
    Some((l[..=a].to_string(), items, after.to_string()))
}

/// The merged order of keys: ours, with the keys only theirs has placed after the key that
/// comes before them in theirs.
fn order(o: &[String], t: &[String]) -> Vec<String> {
    let mut out: Vec<String> = o.to_vec();
    for (i, k) in t.iter().enumerate() {
        if out.contains(k) {
            continue;
        }
        let after = t[..i]
            .iter()
            .rev()
            .find_map(|p| out.iter().position(|x| x == p));
        let pos = match after {
            Some(p) => p + 1,
            None => t[i + 1..]
                .iter()
                .find_map(|p| out.iter().position(|x| x == p))
                .unwrap_or(out.len()),
        };
        out.insert(pos, k.clone());
    }
    out
}

/// Line-by-line three-way merge (diff3): None when the two sides change the same lines.
pub fn diff3(b: &[String], o: &[String], t: &[String]) -> Option<Vec<String>> {
    let ho = hunks(b, o);
    let ht = hunks(b, t);
    let mut all: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for x in &ho {
        let mut dup = false;
        for y in &ht {
            if x.0 == y.0 && x.1 == y.1 && same(&x.2, &y.2) {
                dup = true;
                continue;
            }
            let clash = match (x.0 == x.1, y.0 == y.1) {
                (true, true) => x.0 == y.0,
                (true, false) => y.0 < x.0 && x.0 < y.1,
                (false, true) => x.0 < y.0 && y.0 < x.1,
                (false, false) => x.0 < y.1 && y.0 < x.1,
            };
            if clash {
                return None;
            }
        }
        if !dup {
            all.push(x.clone());
        }
    }
    all.extend(ht);
    all.sort_by_key(|h| (h.0, usize::from(h.0 != h.1)));
    let mut out = Vec::new();
    let mut at = 0;
    for (s, e, ls) in all {
        out.extend(b[at..s].iter().cloned());
        out.extend(ls);
        at = e;
    }
    out.extend(b[at..].iter().cloned());
    Some(out)
}

/// The changes from `a` to `b`: (start in a, end in a, the new lines), from a longest common
/// subsequence of lines.
fn hunks(a: &[String], b: &[String]) -> Vec<(usize, usize, Vec<String>)> {
    let (n, m) = (a.len(), b.len());
    let mut l = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if a[i].trim_end() == b[j].trim_end() {
                l[i + 1][j + 1] + 1
            } else {
                l[i + 1][j].max(l[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    let (mut hs, mut hj) = (None::<usize>, 0);
    while i < n || j < m {
        if i < n && j < m && a[i].trim_end() == b[j].trim_end() {
            if let Some(s) = hs.take() {
                out.push((s, i, b[hj..j].to_vec()));
            }
            i += 1;
            j += 1;
        } else {
            if hs.is_none() {
                hs = Some(i);
                hj = j;
            }
            if j < m && (i == n || l[i][j + 1] >= l[i + 1][j]) {
                j += 1;
            } else {
                i += 1;
            }
        }
    }
    if let Some(s) = hs {
        out.push((s, i, b[hj..j].to_vec()));
    }
    out
}

/// The keys where `x` differs from `b` (two versions of one entry's lines), as deep as both
/// cut into entries: (what, path), what = "changed", `added` or `deleted`.
fn describe(
    b: &[String],
    x: &[String],
    path: &str,
    item: bool,
    added: &str,
    deleted: &str,
    out: &mut Vec<(String, String)>,
) {
    if same(b, x) {
        return;
    }
    if let (Some(kb), Some(kx)) = (kids(b, item), kids(x, item)) {
        if kb == kx {
            let (lb, lx, seq) = if item {
                (
                    item_as_map(b).unwrap_or_default(),
                    item_as_map(x).unwrap_or_default(),
                    false,
                )
            } else {
                (b[1..].to_vec(), x[1..].to_vec(), kb)
            };
            if let (Some(bb), Some(xb)) = (split(&lb, seq), split(&lx, seq)) {
                for e in &xb.ents {
                    let p = sub(path, &e.key, seq);
                    match bb.ents.iter().find(|f| f.key == e.key) {
                        Some(f) => describe(&f.body, &e.body, &p, seq, added, deleted, out),
                        None => out.push((added.to_string(), p)),
                    }
                }
                for f in &bb.ents {
                    if !xb.ents.iter().any(|e| e.key == f.key) {
                        out.push((deleted.to_string(), sub(path, &f.key, seq)));
                    }
                }
                return;
            }
        }
    }
    out.push(("changed".to_string(), path.to_string()));
}

/// A one-line `key: <whole number>` value.
fn number(x: &[String]) -> Option<i64> {
    if x.len() != 1 {
        return None;
    }
    let (_, rest) = x[0].split_once(':')?;
    rest.split_whitespace().next()?.parse().ok()
}

struct Merger {
    rep: Report,
    labels: Labels,
}

impl Merger {
    fn kept(&mut self, b: &[String], o: &[String], path: &str, item: bool) {
        describe(b, o, path, item, "added", "deleted", &mut self.rep.kept);
    }

    fn applied(&mut self, b: &[String], t: &[String], path: &str, item: bool) {
        describe(b, t, path, item, "added", "removed", &mut self.rep.applied);
    }

    fn conflict(&mut self, o: &[String], t: &[String], path: &str, why: &str) -> Vec<String> {
        self.rep.conflicts.push((path.to_string(), why.to_string()));
        let mut v = vec![format!("<<<<<<< {} ({path})", self.labels.ours)];
        v.extend(o.iter().cloned());
        v.push("=======".into());
        v.extend(t.iter().cloned());
        v.push(format!(">>>>>>> {}", self.labels.theirs));
        v
    }

    /// Comment lines: the person's when both changed them.
    fn comments(&mut self, b: &[String], o: &[String], t: &[String]) -> Vec<String> {
        if same(o, b) {
            t.to_vec()
        } else {
            if !same(t, b) && !same(t, o) {
                self.rep.comments_kept += 1;
            }
            o.to_vec()
        }
    }

    /// One value that is not cut further: both changed it.
    fn atomic(
        &mut self,
        b: &[String],
        o: &[String],
        t: &[String],
        path: &str,
        item: bool,
    ) -> Vec<String> {
        if placeholder(b) && placeholder(t) {
            self.rep.kept.push(("changed".into(), path.into()));
            return o.to_vec();
        }
        // the import's sizes are guesses and the person's raise them: the larger holds both
        if path.ends_with("ram_mib") || path.ends_with("size_mib") {
            if let (Some(_), Some(no), Some(nt)) = (number(b), number(o), number(t)) {
                if no >= nt {
                    self.rep.kept.push((
                        "changed".into(),
                        format!("{path} (yours, {no}, is larger than the import's {nt})"),
                    ));
                    return o.to_vec();
                }
                self.rep.applied.push((
                    "changed".into(),
                    format!("{path} (the import's {nt} is larger than yours, {no})"),
                ));
                return t.to_vec();
            }
        }
        if !item && o.len() == 1 && t.len() == 1 && b.len() == 1 {
            if let (Some((pb, ib, _)), Some((po, io, ao)), Some((pt, it, _))) =
                (flow_list(&b[0]), flow_list(&o[0]), flow_list(&t[0]))
            {
                if pb.trim() == po.trim() && po.trim() == pt.trim() {
                    let mut items = Vec::new();
                    for k in order(&io, &it) {
                        let (inb, ino, int) = (ib.contains(&k), io.contains(&k), it.contains(&k));
                        if (ino && (int || !inb)) || (!inb && int) {
                            items.push(k);
                        }
                    }
                    self.rep.kept.push(("changed".into(), path.into()));
                    self.rep.applied.push(("changed".into(), path.into()));
                    return vec![format!("{po}{}]{ao}", items.join(", "))];
                }
            }
        }
        if b.len() > 1 || o.len() > 1 || t.len() > 1 {
            if let Some(x) = diff3(b, o, t) {
                self.rep.kept.push(("changed".into(), path.into()));
                self.rep
                    .applied
                    .push(("changed".into(), format!("{path} (merged line by line)")));
                return x;
            }
        }
        self.conflict(o, t, path, "you changed it and the import changed it")
    }

    /// An entry that all three have.
    fn entry(&mut self, b: &Ent, o: &Ent, t: &Ent, path: &str, item: bool) -> Vec<String> {
        let (ba, oa, ta) = (b.all(), o.all(), t.all());
        if same(&oa, &ba) {
            self.applied(&b.body, &t.body, path, item);
            return ta;
        }
        if same(&ta, &ba) {
            self.kept(&b.body, &o.body, path, item);
            return oa;
        }
        if same(&oa, &ta) {
            return oa;
        }
        let mut out = self.comments(&b.lead, &o.lead, &t.lead);
        out.extend(self.body(&b.body, &o.body, &t.body, path, item));
        out
    }

    /// An entry's own lines, when both sides changed them.
    fn body(
        &mut self,
        b: &[String],
        o: &[String],
        t: &[String],
        path: &str,
        item: bool,
    ) -> Vec<String> {
        if same(o, b) {
            self.applied(b, t, path, item);
            return t.to_vec();
        }
        if same(t, b) {
            self.kept(b, o, path, item);
            return o.to_vec();
        }
        if same(o, t) {
            return o.to_vec();
        }
        let k = (kids(b, item), kids(o, item), kids(t, item));
        if let (Some(kb), Some(ko), Some(kt)) = k {
            if kb == ko && ko == kt {
                if item {
                    let col = indent(&o[0]);
                    let (mb, mo, mt) = (
                        item_as_map(b).unwrap_or_default(),
                        item_as_map(o).unwrap_or_default(),
                        item_as_map(t).unwrap_or_default(),
                    );
                    let save = self.rep.clone();
                    if let Some(x) = self.block(&mb, &mo, &mt, false, path) {
                        if let Some(x) = item_from_map(x, col) {
                            return x;
                        }
                    }
                    self.rep = save;
                } else {
                    let head = self.comments(&b[..1], &o[..1], &t[..1]);
                    let save = self.rep.clone();
                    if let Some(x) = self.block(&b[1..], &o[1..], &t[1..], kb, path) {
                        let mut v = head;
                        v.extend(x);
                        return v;
                    }
                    self.rep = save;
                }
            }
        }
        self.atomic(b, o, t, path, item)
    }

    /// Merge one block (a mapping, or a sequence when `seq`). None when a side does not cut
    /// into entries; the caller then merges it as one value.
    fn block(
        &mut self,
        b: &[String],
        o: &[String],
        t: &[String],
        seq: bool,
        path: &str,
    ) -> Option<Vec<String>> {
        let bb = if b.iter().any(|l| is_content(l)) {
            split(b, seq)?
        } else {
            Blk {
                ents: Vec::new(),
                tail: b.to_vec(),
            }
        };
        let ob = split(o, seq)?;
        let tb = split(t, seq)?;
        let find = |x: &Blk, k: &str| x.ents.iter().find(|e| e.key == k).cloned();
        let okeys: Vec<String> = ob.ents.iter().map(|e| e.key.clone()).collect();
        let tkeys: Vec<String> = tb.ents.iter().map(|e| e.key.clone()).collect();
        let mut out = Vec::new();
        for k in order(&okeys, &tkeys) {
            let p = sub(path, &k, seq);
            let (eb, eo, et) = (find(&bb, &k), find(&ob, &k), find(&tb, &k));
            match (eb, eo, et) {
                (Some(b), Some(o), Some(t)) => out.extend(self.entry(&b, &o, &t, &p, seq)),
                (Some(b), Some(o), None) => {
                    if same(&o.body, &b.body) {
                        self.rep.applied.push(("removed".into(), p));
                    } else {
                        out.extend(self.conflict(
                            &o.all(),
                            &[],
                            &p,
                            "you changed it and the import removed it",
                        ));
                    }
                }
                (Some(b), None, Some(t)) => {
                    if same(&t.body, &b.body) || (placeholder(&b.body) && placeholder(&t.body)) {
                        self.rep.kept.push(("deleted".into(), p));
                    } else {
                        out.extend(self.conflict(
                            &[],
                            &t.all(),
                            &p,
                            "you deleted it and the import changed it",
                        ));
                    }
                }
                (None, Some(o), None) => {
                    self.rep.kept.push(("added".into(), p));
                    out.extend(o.all());
                }
                (None, None, Some(t)) => {
                    self.rep.applied.push(("added".into(), p));
                    out.extend(t.all());
                }
                (None, Some(o), Some(t)) => {
                    if same(&o.all(), &t.all()) {
                        out.extend(o.all());
                    } else {
                        out.extend(self.both_added(&o, &t, &p, seq));
                    }
                }
                (Some(_), None, None) | (None, None, None) => {}
            }
        }
        out.extend(self.comments(&bb.tail, &ob.tail, &tb.tail));
        Some(out)
    }

    /// A key that the record lacks and both sides wrote: merged against nothing.
    fn both_added(&mut self, o: &Ent, t: &Ent, path: &str, item: bool) -> Vec<String> {
        let mut out = self.comments(&[], &o.lead, &t.lead);
        let (ko, kt) = (kids(&o.body, item), kids(&t.body, item));
        if let (Some(a), Some(b)) = (ko, kt) {
            if a == b && !item {
                let save = self.rep.clone();
                if let Some(x) = self.block(&[], &o.body[1..], &t.body[1..], a, path) {
                    out.push(o.body[0].clone());
                    out.extend(x);
                    return out;
                }
                self.rep = save;
            }
        }
        self.conflict(
            &o.all(),
            &t.all(),
            path,
            "you added it and the import added it, with other values",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        lines(s)
    }

    #[test]
    fn keys_of_lines() {
        assert_eq!(map_key("name: x"), Some(("name".into(), false)));
        assert_eq!(map_key("guest:   # c"), Some(("guest".into(), true)));
        assert_eq!(
            map_key("    /etc/hosts: |"),
            Some(("/etc/hosts".into(), false))
        );
        assert_eq!(map_key("\"a: b\": 1"), Some(("\"a: b\"".into(), false)));
        assert_eq!(map_key("- name: x"), None);
        assert_eq!(map_key("http://x"), None);
        assert_eq!(map_key("{a: b}"), None);
    }

    #[test]
    fn items_are_matched_by_name_id_or_dst() {
        assert_eq!(item_key(&v("  - name: vote\n    port: 80")), "name=vote");
        assert_eq!(item_key(&v("  - id: a.b\n    cmd: x")), "id=a.b");
        assert_eq!(
            item_key(&v("  - {src: /etc/hosts, dst: /etc/hosts}")),
            "dst=/etc/hosts"
        );
        assert_eq!(item_key(&v("  - kill")), "text=- kill");
    }

    #[test]
    fn diff3_merges_changes_of_different_lines() {
        let b = v("a\nb\nc\nd");
        let o = v("a\nB\nc\nd");
        let t = v("a\nb\nc\nd\ne");
        assert_eq!(diff3(&b, &o, &t).unwrap(), v("a\nB\nc\nd\ne"));
        // a change of a line and a line added right below it
        let t2 = v("a\nb\nb2\nc\nd");
        assert_eq!(diff3(&b, &o, &t2).unwrap(), v("a\nB\nb2\nc\nd"));
        // both change the same line
        assert_eq!(diff3(&b, &o, &v("a\nX\nc\nd")), None);
    }

    #[test]
    fn flow_lists_merge_as_sets() {
        let l = Labels {
            ours: "o".into(),
            theirs: "t".into(),
        };
        let (m, r) = merge(
            "faults: [kill, pause, disk]\n",
            "faults: [kill, pause]   # no disk\n",
            "faults: [kill, pause, disk, clock]\n",
            &l,
        );
        assert_eq!(m, "faults: [kill, pause, clock]   # no disk\n");
        assert!(r.conflicts.is_empty());
    }
}
