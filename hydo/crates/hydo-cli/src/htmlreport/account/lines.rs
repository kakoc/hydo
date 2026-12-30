//! The pieces of a log that an account quotes: the places in the code that a line names (a
//! stack frame, a traceback, a `file:line` of a log record) and the lines that say why a request
//! failed. Pure functions of the text, so that every account is deterministic and testable.

/// The extensions of source files whose `file:line` a line can name.
const SOURCE_EXT: &[&str] = &[
    "rs", "go", "py", "php", "js", "mjs", "cjs", "ts", "tsx", "jsx", "java", "kt", "rb", "c", "cc",
    "cpp", "h", "hpp", "cs", "ex", "exs", "scala", "swift", "lua", "pl", "erl", "zig",
];

/// Folders of libraries, runtimes and the language itself: a place there is not the
/// application's code.
const LIBRARY_PARTS: &[&str] = &[
    "/node_modules/",
    "/vendor/",
    "site-packages/",
    "dist-packages/",
    "/usr/lib/",
    "/usr/local/lib/",
    "/rustc/",
    ".cargo/registry",
    "/go/pkg/mod/",
    "/pkg/mod/",
    "node:internal",
    "internal/",
    "/runtime/",
    "<anonymous>",
    "/gems/",
    "/lib/python",
    "/jdk/",
];

/// A place in the code: the file as the line names it and the line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    pub line: u64,
    /// The function the line names with the place, when it names one.
    pub function: Option<String>,
    /// The place is in a library or the runtime, not in the application.
    pub library: bool,
}

impl Place {
    pub fn words(&self) -> String {
        match &self.function {
            Some(f) => format!("{}:{} ({f})", self.file, self.line),
            None => format!("{}:{}", self.file, self.line),
        }
    }
}

fn is_library(file: &str) -> bool {
    let f = file.to_ascii_lowercase();
    LIBRARY_PARTS.iter().any(|p| f.contains(p))
}

fn has_source_ext(file: &str) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && SOURCE_EXT.contains(&ext))
}

/// The characters a file's path is made of in a log line.
fn path_char(c: char) -> bool {
    c.is_alphanumeric() || "/._-@+~$".contains(c)
}

/// The function a frame names before its place: `at handle (/app/a.js:3:9)` is `handle`,
/// `at com.x.Y.run(Y.java:12)` is `com.x.Y.run`, `File "a.py", line 3, in save` is `save`.
fn function_of(line: &str, start: usize, end: usize) -> Option<String> {
    // Python: `, in <name>` after the place
    if let Some(i) = line[end..].find(", in ") {
        let name: String = line[end + i + 5..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || "_.<>".contains(*c))
            .collect();
        if !name.is_empty() {
            return Some(name);
        }
    }
    // `at name (place)` and `at name(place)`
    let before = line[..start].trim_end_matches(['(', ' ']);
    let at = before.rfind(" at ").map(|i| i + 1).or_else(|| {
        before
            .trim_start()
            .starts_with("at ")
            .then(|| before.len() - before.trim_start().len())
    })?;
    let name = before[at + 3..].trim();
    (!name.is_empty() && !name.contains(' ') && name.len() <= 80).then(|| name.to_string())
}

/// Every place in the code that `line` names, in its order.
pub fn places(line: &str) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    let b: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0;
    while i < b.len() {
        if !path_char(b[i].1) || (i > 0 && path_char(b[i - 1].1)) {
            i += 1;
            continue;
        }
        // a word of path characters
        let mut j = i;
        while j < b.len() && path_char(b[j].1) {
            j += 1;
        }
        let start = b[i].0;
        let end = b.get(j).map_or(line.len(), |x| x.0);
        let word = line[start..end].trim_end_matches('.');
        let rest = &line[end..];
        // `file.ext:12`, `file.ext:12:5`, `file.ext(12)`, `file.ext", line 12`, `file.ext line 12`
        let num = |s: &str| -> Option<u64> {
            let d: String = s.chars().take_while(char::is_ascii_digit).collect();
            d.parse().ok()
        };
        let (file, n) = if let Some(r) = rest.strip_prefix(':') {
            (word.to_string(), num(r))
        } else if let Some(r) = rest.strip_prefix('(') {
            (word.to_string(), num(r))
        } else if let Some(r) = rest
            .strip_prefix("\", line ")
            .or_else(|| rest.strip_prefix(", line "))
            .or_else(|| rest.strip_prefix(" line "))
            .or_else(|| rest.strip_prefix(" on line "))
        {
            (word.to_string(), num(r))
        } else {
            (word.to_string(), None)
        };
        if let Some(n) = n.filter(|n| *n > 0) {
            if has_source_ext(&file) && !out.iter().any(|p| p.file == file && p.line == n) {
                out.push(Place {
                    library: is_library(&file),
                    function: function_of(line, start, end),
                    file,
                    line: n,
                });
            }
        }
        i = j;
    }
    out
}

/// The places of a text (a log, a stack), the application's first, at most `max`, each once.
pub fn app_places(text: &str, max: usize) -> Vec<Place> {
    let mut all: Vec<Place> = Vec::new();
    for l in text.lines() {
        for p in places(l) {
            if !all.iter().any(|q| q.file == p.file && q.line == p.line) {
                all.push(p);
            }
        }
    }
    let mut v: Vec<Place> = all.iter().filter(|p| !p.library).cloned().collect();
    if v.is_empty() {
        // no place of the application's own: the first library place only
        v = all.into_iter().take(1).collect();
    }
    v.truncate(max);
    v
}

/// Words that make an error line harmless (a count of zero errors, a setting).
const HARMLESS: &[&str] = &[
    "0 errors",
    "no error",
    "error_reporting",
    "errorlog",
    "error_log",
    "deprecat",
    "errors: 0",
    "failed=0",
];

/// A line's shape: its digit runs as `#`, so that lines that differ only in a time, a process id
/// or a count are one line.
pub fn shape(l: &str) -> String {
    let mut out = String::new();
    let mut num = false;
    for c in l.chars() {
        if c.is_ascii_digit() {
            if !num {
                out.push('#');
            }
            num = true;
        } else {
            num = false;
            out.push(c);
        }
    }
    out
}

/// The marks of a log line at an error level or worse, in the forms programs write them.
const ERROR_LEVELS: &[&str] = &[
    "critical",
    "fatal",
    "panic",
    "[error]",
    "[err]",
    "error:",
    " error ",
    "level=error",
    "\"level\":\"error\"",
    "exception",
    "traceback",
];

/// Notes about the guest's limits that programs print at every start (a file limit, memory
/// overcommit): never the cause of a failure under faults.
const START_NOTES: &[&str] = &["open files", "ulimit", "overcommit", "telemetry"];

/// The lines of a log at an error level or worse (never a warning), each shape once with how
/// often it came, in the order of their first line, at most `max`, each at most `chars`
/// characters.
pub fn error_lines(log: &str, max: usize, chars: usize) -> Vec<(String, usize)> {
    let mut out: Vec<(String, String, usize)> = Vec::new();
    for l in log.lines() {
        let l = crate::inspect::diagnose::strip_ansi(l);
        let l: String = l.split_whitespace().collect::<Vec<_>>().join(" ");
        let low = format!(" {} ", l.to_lowercase());
        if l.is_empty()
            || !ERROR_LEVELS.iter().any(|w| low.contains(w))
            || low.contains("warn")
            || START_NOTES.iter().any(|w| low.contains(w))
            || HARMLESS.iter().any(|w| low.contains(w))
        {
            continue;
        }
        let sh = shape(&l);
        match out.iter_mut().find(|(s, _, _)| *s == sh) {
            Some(e) => e.2 += 1,
            None => out.push((sh, l, 1)),
        }
    }
    out.into_iter()
        .take(max)
        .map(|(_, l, n)| (super::super::page::cut(&l, chars), n))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_of_the_common_languages() {
        let p = places(r#"  File "/app/pretix/api/views/order.py", line 712, in create"#);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].file, "/app/pretix/api/views/order.py");
        assert_eq!(p[0].line, 712);
        assert_eq!(p[0].function.as_deref(), Some("create"));
        assert!(!p[0].library);
        let p = places("    at createOrderFunc (/app/packages/evershop/dist/modules/checkout/services/orderCreator.js:201:13)");
        assert_eq!(p[0].line, 201);
        assert_eq!(p[0].function.as_deref(), Some("createOrderFunc"));
        let p = places("PHP Fatal error: Uncaught Error in /var/www/html/src/Timesheet/TimesheetService.php:131");
        assert_eq!(
            p[0].file,
            "/var/www/html/src/Timesheet/TimesheetService.php"
        );
        assert_eq!(p[0].line, 131);
        let p = places("thread 'main' panicked at src/server/routes.rs:42:9:");
        assert_eq!(
            (p[0].file.as_str(), p[0].line),
            ("src/server/routes.rs", 42)
        );
        let p = places("\tat org.x.Store.save(Store.java:88)");
        assert_eq!((p[0].file.as_str(), p[0].line), ("Store.java", 88));
        assert_eq!(p[0].function.as_deref(), Some("org.x.Store.save"));
        let p = places("/go/pkg/mod/github.com/x/y@v1.2.3/z.go:12 +0x1d");
        assert!(p[0].library);
        // not a place: a time, an address, a version
        assert!(places("2026-12-24 10:11:12 listening on 10.89.0.11:7419 v1.10.0").is_empty());
        assert!(places("loaded config.json:3").is_empty());
    }

    #[test]
    fn app_places_come_before_libraries() {
        let t =
            "at x (/app/node_modules/pg/lib/client.js:526:17)\nat save (/app/src/orders.js:40:3)\n";
        let p = app_places(t, 3);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].file, "/app/src/orders.js");
        let p = app_places(
            "at x (/app/node_modules/pg/lib/client.js:526:17)\nat y (/app/node_modules/pg/lib/q.js:1:2)\n",
            3,
        );
        assert_eq!(p.len(), 1);
        assert!(p[0].library);
    }

    #[test]
    fn error_lines_leave_out_warnings_and_start_notes() {
        let log = "[2026-12-25 00:00:47 +0000] [461] [CRITICAL] WORKER TIMEOUT (pid:466)\n\
                   [2026-12-25 00:01:03 +0000] [461] [CRITICAL] WORKER TIMEOUT (pid:467)\n\
                   production.WARNING: Telemetry event error {\"e\":1}\n\
                   645:M 29 Dec # Server can't set maximum open files because of OS error: x\n\
                   2026-12-24 UTC [446] ERROR:  duplicate key value\n";
        let v = error_lines(log, 5, 200);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0].1, 2);
        assert!(v[1].0.contains("duplicate key"));
    }
}
