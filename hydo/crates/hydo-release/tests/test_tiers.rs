//! Every test of the workspace is in a test tier (Milestone 171; docs/CI.md, "Test tiers").
//!
//! `ci/test-tiers.txt` names every test binary of the workspace, as cargo-nextest names it, with
//! its tier:
//!
//! - `fast`: run on every push and pull request (for the packages the change can affect,
//!   `ci/affected-packages.sh`) and in the full tier;
//! - `full`: run only in the full tier: nightly, on demand, and before a release
//!   (docs/RELEASING.md step 1), which runs every test of the workspace with
//!   `cargo test --locked --release --workspace`.
//!
//! The ids: `<package>` for a library's unit tests, `<package>::bin/<name>` for a program's,
//! `<package>::<name>` for an integration test (tests/<name>.rs: its own test program, or, in a
//! crate whose integration tests are one program, the module <name> of its program `it`;
//! ci/consolidate-tests.sh, docs/CI.md "One test program per crate"), `<package>::example/<name>`
//! and `<package>::bench/<name>` for an example or bench with `test = true`, and
//! `<package>::doctest` for a library's documentation examples (cargo-nextest does not run those,
//! so they are `full`).
//!
//! This test fails when a test binary or folded test file of the workspace has no line (a new
//! tests/<name>.rs, a new program), when a line names one that does not exist, when a line is
//! doubled or its tier is unknown, when a library with `doctest = false` has a documentation
//! example that rustdoc would test (it would never run; a Markdown file the crate makes its
//! documentation with `#![doc = include_str!(..)]`, such as its README, counts), when a tests/*.rs of a workspace crate is
//! in no test program (a crate with `autotests = false` compiles only the files it names), when a
//! folded program's tests/main.rs holds a test of its own (no tier line would name it), and when a
//! program or library with `test = false` has a unit test (it would never run).

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn top() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
}

fn metadata() -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = std::process::Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--offline",
        ])
        .current_dir(top())
        .output()
        .expect("cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn kinds(t: &Value) -> Vec<&str> {
    t["kind"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect()
}

/// The modules a folded test program's tests/main.rs declares that are test files (tests/<m>.rs),
/// not support directories (tests/<m>/mod.rs).
fn folded_modules(main: &Path) -> Vec<String> {
    let dir = main.parent().unwrap();
    std::fs::read_to_string(main)
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().strip_prefix("mod ")?.strip_suffix(';'))
        .filter(|m| dir.join(format!("{m}.rs")).is_file())
        .map(str::to_string)
        .collect()
}

/// Whether a target is a crate's one integration-test program (tests/main.rs).
fn is_folded_program(t: &Value) -> bool {
    kinds(t).contains(&"test") && t["src_path"].as_str().unwrap().ends_with("/tests/main.rs")
}

/// The test binaries of the workspace (nextest's ids; for a folded program, its test files'
/// modules) and, per library with `doctest = false`, its source directory.
fn binaries(meta: &Value) -> (Vec<String>, Vec<(String, PathBuf)>) {
    let members: Vec<&str> = meta["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    let mut ids = Vec::new();
    let mut no_doctest = Vec::new();
    for p in meta["packages"].as_array().unwrap() {
        if !members.contains(&p["id"].as_str().unwrap()) {
            continue;
        }
        let pkg = p["name"].as_str().unwrap();
        for t in p["targets"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            let k = kinds(t);
            let lib = k
                .iter()
                .any(|k| matches!(*k, "lib" | "rlib" | "proc-macro" | "dylib"));
            if t["test"].as_bool().unwrap_or(false) && is_folded_program(t) {
                let main = Path::new(t["src_path"].as_str().unwrap());
                ids.extend(folded_modules(main).iter().map(|m| format!("{pkg}::{m}")));
            } else if t["test"].as_bool().unwrap_or(false) {
                let id = if lib {
                    pkg.to_string()
                } else if k.contains(&"bin") {
                    format!("{pkg}::bin/{name}")
                } else if k.contains(&"test") {
                    format!("{pkg}::{name}")
                } else if k.contains(&"example") {
                    format!("{pkg}::example/{name}")
                } else if k.contains(&"bench") {
                    format!("{pkg}::bench/{name}")
                } else {
                    panic!("{pkg}: a test target of kind {k:?}")
                };
                ids.push(id);
            }
            if lib {
                if t["doctest"].as_bool().unwrap_or(false) {
                    ids.push(format!("{pkg}::doctest"));
                } else {
                    let src = PathBuf::from(t["src_path"].as_str().unwrap());
                    no_doctest.push((pkg.to_string(), src.parent().unwrap().to_path_buf()));
                }
            }
        }
    }
    ids.sort();
    (ids, no_doctest)
}

fn tiers() -> BTreeMap<String, String> {
    let path = top().join("ci/test-tiers.txt");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut m = BTreeMap::new();
    for (n, l) in text.lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        assert_eq!(
            f.len(),
            2,
            "ci/test-tiers.txt:{}: `<id> <tier>`: {l}",
            n + 1
        );
        assert!(
            matches!(f[1], "fast" | "full"),
            "ci/test-tiers.txt:{}: the tier is fast or full: {l}",
            n + 1
        );
        assert!(
            m.insert(f[0].to_string(), f[1].to_string()).is_none(),
            "ci/test-tiers.txt:{}: {} is listed twice",
            n + 1,
            f[0]
        );
    }
    m
}

#[test]
fn every_test_binary_is_in_a_tier() {
    let (ids, _) = binaries(&metadata());
    let t = tiers();
    let missing: Vec<&String> = ids.iter().filter(|i| !t.contains_key(*i)).collect();
    let stale: Vec<&String> = t.keys().filter(|i| !ids.contains(i)).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "ci/test-tiers.txt is not the workspace's list of test binaries and folded test files.\n\
         Not in a tier (add a line `<id> fast`, or `full` for a slow test whose code rarely \
         changes; docs/CI.md \"Test tiers\"): {missing:?}\n\
         Listed but not a test binary or folded test file any more (remove the line): {stale:?}"
    );
    for (id, tier) in &t {
        if id.ends_with("::doctest") {
            assert_eq!(
                tier, "full",
                "{id}: cargo-nextest does not run documentation examples, so they are `full`"
            );
        }
    }
}

/// Whether a fenced block's info string makes rustdoc test it (Rust code that is not `ignore`d).
fn is_tested_example(info: &str) -> bool {
    const RUST: &[&str] = &[
        "rust",
        "no_run",
        "should_panic",
        "compile_fail",
        "test_harness",
        "standalone_crate",
        "edition2015",
        "edition2018",
        "edition2021",
        "edition2024",
    ];
    let tokens: Vec<&str> = info
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    tokens.iter().all(|t| RUST.contains(t))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_documentation_example_is_switched_off() {
    let (_, no_doctest) = binaries(&metadata());
    let mut found = Vec::new();
    for (pkg, dir) in no_doctest {
        let mut files = Vec::new();
        rust_files(&dir, &mut files);
        files.sort();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            let mut open = false;
            for (n, l) in text.lines().enumerate() {
                let l = l.trim_start();
                // a Markdown file made documentation (`#![doc = include_str!("../README.md")]`):
                // each of its fenced blocks is a documentation example too
                if let Some(md) = l
                    .strip_prefix("#![doc = include_str!(\"")
                    .and_then(|r| r.strip_suffix("\")]"))
                {
                    let path = f.parent().unwrap().join(md);
                    let text = std::fs::read_to_string(&path).unwrap();
                    let mut open = false;
                    for (m, l) in text.lines().enumerate() {
                        let Some(info) = l.trim_start().strip_prefix("```") else {
                            continue;
                        };
                        open = !open;
                        if open && is_tested_example(info.trim()) {
                            found.push(format!("{pkg}: {}:{}", path.display(), m + 1));
                        }
                    }
                    continue;
                }
                let Some(doc) = l.strip_prefix("///").or_else(|| l.strip_prefix("//!")) else {
                    continue;
                };
                let Some(info) = doc.trim_start().strip_prefix("```") else {
                    continue;
                };
                if open {
                    open = false;
                    continue;
                }
                open = true;
                if is_tested_example(info.trim()) {
                    found.push(format!("{pkg}: {}:{}", f.display(), n + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "documentation examples in libraries with `doctest = false` (they would never run): \
         {found:#?}\nRemove `doctest = false` from the package's [lib] and add `<package>::doctest \
         full` to ci/test-tiers.txt, or mark the block `text` or `ignore`."
    );
}

/// The workspace members: name, directory and targets.
fn member_targets(meta: &Value) -> Vec<(String, PathBuf, Vec<Value>)> {
    let members: Vec<&str> = meta["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| members.contains(&p["id"].as_str().unwrap()))
        .map(|p| {
            let dir = Path::new(p["manifest_path"].as_str().unwrap())
                .parent()
                .unwrap()
                .to_path_buf();
            let targets = p["targets"].as_array().unwrap().clone();
            (p["name"].as_str().unwrap().to_string(), dir, targets)
        })
        .collect()
}

/// Whether Rust source holds a test (`#[test]`, or a `#[cfg(test)]` item).
fn has_test(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("#[test]") || l.starts_with("#[cfg(test)]")
    })
}

#[test]
fn every_test_file_is_in_a_test_program() {
    let meta = metadata();
    let mut lost = Vec::new();
    let mut own_tests = Vec::new();
    for (pkg, dir, targets) in member_targets(&meta) {
        let tests = dir.join("tests");
        let Ok(rd) = std::fs::read_dir(&tests) else {
            continue;
        };
        let mut covered: Vec<PathBuf> = Vec::new();
        for t in &targets {
            let src = PathBuf::from(t["src_path"].as_str().unwrap());
            if is_folded_program(t) {
                for m in folded_modules(&src) {
                    covered.push(tests.join(format!("{m}.rs")));
                }
                if has_test(&std::fs::read_to_string(&src).unwrap()) {
                    own_tests.push(src.display().to_string());
                }
            }
            covered.push(src);
        }
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "rs"))
            .collect();
        files.sort();
        for f in files {
            if !covered.contains(&f) {
                lost.push(format!("{pkg}: {}", f.display()));
            }
        }
    }
    assert!(
        lost.is_empty(),
        "integration-test files in no test program (their crate has `autotests = false`, so \
         Cargo compiles only the files tests/main.rs or a [[test]] names): {lost:#?}\nRun \
         ci/consolidate-tests.sh, then cargo fmt (docs/CI.md \"One test program per crate\")."
    );
    assert!(
        own_tests.is_empty(),
        "a crate's tests/main.rs is written by ci/consolidate-tests.sh and holds only module \
         declarations; move these tests into a tests/<name>.rs: {own_tests:#?}"
    );
}

/// The calls that change the environment of the whole test process, as code (not inside a
/// string: hydo-config's inventory test names them in its list of calls).
fn sets_the_environment(text: &str) -> Vec<usize> {
    let mut at = Vec::new();
    for call in ["env::set_var(", "env::remove_var("] {
        for (i, _) in text.match_indices(call) {
            let before = text[..i].trim_end_matches("std::");
            let line = before.rsplit('\n').next().unwrap_or("");
            if !before.ends_with('"') && !line.trim_start().starts_with("//") {
                at.push(text[..i].matches('\n').count() + 1);
            }
        }
    }
    at.sort();
    at
}

/// Milestone 532: no test file folded into a crate's program `it` sets the process environment.
/// cargo test runs the tests of one program as threads of one process, so a variable one test
/// sets is seen by the tests of every other file of the program at a random moment, a flake
/// that appears about once in tens of runs. Such a file stays its own program (`SEPARATE` in
/// ci/consolidate-tests.sh, with a lock of its own around the tests that set variables), or it
/// passes the values to the code under test or to the program it starts (`Command::env`).
#[test]
fn a_folded_test_file_never_sets_the_environment() {
    let meta = metadata();
    let mut found = Vec::new();
    for (pkg, _dir, targets) in member_targets(&meta) {
        for t in &targets {
            if !is_folded_program(t) {
                continue;
            }
            let main = PathBuf::from(t["src_path"].as_str().unwrap());
            for m in folded_modules(&main) {
                let f = main.parent().unwrap().join(format!("{m}.rs"));
                let text = std::fs::read_to_string(&f).unwrap();
                for line in sets_the_environment(&text) {
                    found.push(format!("{pkg}: {}:{line}", f.display()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "test files of a folded program `it` that set the process environment, which the other \
         files' tests share: {found:#?}\nPass the value to the code or with Command::env, or keep \
         the file its own program (SEPARATE in ci/consolidate-tests.sh) with a lock around its \
         tests that set variables."
    );
    // the check finds a call, and not the name of one inside a string or a comment (the sample
    // is spelled with SET, so that this file holds no call itself)
    let sample = "x\n    std::env::SET(\"A\", \"1\");\n  \"env::SET(\",\n// env::SET(\n";
    assert_eq!(
        sets_the_environment(&sample.replace("SET", "set_var")),
        vec![2]
    );
}

#[test]
fn no_unit_test_is_switched_off() {
    let meta = metadata();
    let mut found = Vec::new();
    for (pkg, _dir, targets) in member_targets(&meta) {
        let bins: Vec<PathBuf> = targets
            .iter()
            .filter(|t| kinds(t).contains(&"bin"))
            .map(|t| PathBuf::from(t["src_path"].as_str().unwrap()))
            .collect();
        for t in &targets {
            if t["test"].as_bool().unwrap_or(false) {
                continue;
            }
            let k = kinds(t);
            let src = PathBuf::from(t["src_path"].as_str().unwrap());
            let name = t["name"].as_str().unwrap();
            if k.contains(&"bin") {
                // a program with `test = false` is one file: modules of its own could hold tests
                let text = std::fs::read_to_string(&src).unwrap();
                let modules = text.lines().any(|l| {
                    let l = l.trim_start();
                    (l.starts_with("mod ") || l.starts_with("pub mod ")) && l.ends_with(';')
                });
                if has_test(&text) || modules {
                    found.push(format!("{pkg} program {name}: {}", src.display()));
                }
            } else if k.iter().any(|k| matches!(*k, "lib" | "rlib")) {
                // a library with `test = false`: every file of its directory but the programs'
                let mut files = Vec::new();
                rust_files(src.parent().unwrap(), &mut files);
                for f in files {
                    if bins.contains(&f) || f.components().any(|c| c.as_os_str() == "bin") {
                        continue;
                    }
                    if has_test(&std::fs::read_to_string(&f).unwrap()) {
                        found.push(format!("{pkg} library: {}", f.display()));
                    }
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "unit tests in a program or library with `test = false` (they would never run): \
         {found:#?}\nRemove `test = false` from its [[bin]] or [lib] in Cargo.toml and add its \
         line to ci/test-tiers.txt (`<package>::bin/<name> fast` or `<package> fast`)."
    );
}

#[test]
fn the_tier_check_sees_documentation_examples() {
    assert!(is_tested_example(""));
    assert!(is_tested_example("no_run"));
    assert!(is_tested_example("rust,should_panic"));
    assert!(!is_tested_example("text"));
    assert!(!is_tested_example("ignore"));
    assert!(!is_tested_example("sh"));
    assert!(!is_tested_example("rust,ignore"));
}
