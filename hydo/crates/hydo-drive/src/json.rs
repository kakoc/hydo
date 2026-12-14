//! A small JSON reader for the answers that the list, aggregate and job lines judge (Milestone
//! 429, tentative number): a value tree, a dotted path into it, and the words of its leaves. The
//! older lines keep `net::json_path`, which finds a field by its name without a parser.

/// A JSON value. Numbers keep their text, so an id such as `17` and `"17"` compare as words.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn lit(&mut self, w: &str, v: Value) -> Option<Value> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Some(v)
        } else {
            None
        }
    }

    fn string(&mut self) -> Option<String> {
        // after the opening quote
        let mut o: Vec<u8> = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(o).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'n' => o.push(b'\n'),
                        b't' => o.push(b'\t'),
                        b'r' => o.push(b'\r'),
                        b'b' => o.push(8),
                        b'f' => o.push(12),
                        b'u' => {
                            let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            let mut cp = u32::from_str_radix(h, 16).ok()?;
                            // a surrogate pair
                            if (0xd800..0xdc00).contains(&cp)
                                && self.b[self.i..].starts_with(b"\\u")
                            {
                                let l = std::str::from_utf8(self.b.get(self.i + 2..self.i + 6)?)
                                    .ok()?;
                                if let Ok(lo) = u32::from_str_radix(l, 16) {
                                    if (0xdc00..0xe000).contains(&lo) {
                                        cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
                                        self.i += 6;
                                    }
                                }
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            o.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => o.push(other),
                    }
                }
                _ => o.push(c),
            }
        }
        None
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 64 {
            return None;
        }
        self.ws();
        let c = *self.b.get(self.i)?;
        match c {
            b'{' => {
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(Value::Obj(o));
                }
                loop {
                    self.ws();
                    if self.b.get(self.i) != Some(&b'"') {
                        return None;
                    }
                    self.i += 1;
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return None;
                    }
                    self.i += 1;
                    let v = self.value(depth + 1)?;
                    o.push((k, v));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Some(Value::Obj(o));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(Value::Arr(o));
                }
                loop {
                    o.push(self.value(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Some(Value::Arr(o));
                        }
                        _ => return None,
                    }
                }
            }
            b'"' => {
                self.i += 1;
                self.string().map(Value::Str)
            }
            b't' => self.lit("true", Value::Bool(true)),
            b'f' => self.lit("false", Value::Bool(false)),
            b'n' => self.lit("null", Value::Null),
            _ => {
                let s = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                if self.i == s {
                    return None;
                }
                std::str::from_utf8(&self.b[s..self.i])
                    .ok()
                    .map(|t| Value::Num(t.to_string()))
            }
        }
    }
}

/// The value of a JSON text, or None when it is no JSON.
pub fn parse(text: &str) -> Option<Value> {
    let mut p = P {
        b: text.as_bytes(),
        i: 0,
    };
    let v = p.value(0)?;
    p.ws();
    (p.i == p.b.len()).then_some(v)
}

impl Value {
    /// The value at a dotted path: names of objects' fields and numbers of arrays' elements
    /// (`data.0.count`); `.` or an empty path is the value itself.
    pub fn at(&self, path: &str) -> Option<&Value> {
        let mut v = self;
        for part in path.split('.').filter(|p| !p.is_empty()) {
            v = match v {
                Value::Obj(o) => o.iter().find(|(k, _)| k == part).map(|x| &x.1)?,
                Value::Arr(a) => a.get(part.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(v)
    }

    /// A number, or a string that holds one (APIs send counts both ways).
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Num(n) | Value::Str(n) => n
                .parse::<i64>()
                .ok()
                .or_else(|| n.parse::<f64>().ok().map(|f| f as i64)),
            _ => None,
        }
    }

    /// The number of elements of an array, or of fields of an object.
    pub fn len(&self) -> Option<usize> {
        match self {
            Value::Arr(a) => Some(a.len()),
            Value::Obj(o) => Some(o.len()),
            _ => None,
        }
    }

    /// Whether an array or an object has no element (None for any other value).
    pub fn is_empty(&self) -> Option<bool> {
        self.len().map(|n| n == 0)
    }

    /// A string's text or a number's digits.
    pub fn word(&self) -> Option<&str> {
        match self {
            Value::Num(n) | Value::Str(n) => Some(n),
            _ => None,
        }
    }

    /// Every string and number of the value, at any depth: what a list holds, as words.
    pub fn words(&self, out: &mut std::collections::BTreeSet<String>) {
        match self {
            Value::Num(n) | Value::Str(n) => {
                out.insert(n.clone());
            }
            Value::Arr(a) => a.iter().for_each(|v| v.words(out)),
            Value::Obj(o) => o.iter().for_each(|(_, v)| v.words(out)),
            _ => {}
        }
    }
}
