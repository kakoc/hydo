//! Report first, shrink later (Milestone 387, docs/design/time-to-first-bug.md, "Report first,
//! shrink later").
//!
//! The explorer writes `exploration.json`, `report.md` and `stats.json` once its first runs and
//! the re-runs of each failure are done, before any shrink ends. Each failure then carries its
//! problem's shrink state ([`hydo_results::shrink_state`]), and a problem without its minimal
//! schedule shows its failing run's schedule and the command that replays it. The shrinks run
//! after that in the pool's last queue, and the report is written again as each one ends.
//!
//! `UNSHRUNK` keeps what a shrink starts from (the failing run's record, its chain number and
//! its fault kinds) for every shrink that has not ended. `hydo explore --shrink-later` leaves
//! every one there, and so does an exploration that was stopped during its shrinks.
//! `hydo shrink <explore dir> --problem N` ([`shrink_main`]) shrinks one problem from it later,
//! with the explorer's own shrinker, and puts the minimal schedule into the same folder:
//! `exploration.json`, `report.md` and `events.jsonl` (the shrink's runs and its record before
//! the stream's end record). The shrink of every problem gives the documents of an exploration
//! that shrank as it went.

use super::*;

/// The file of the shrinks that have not ended, in an exploration's folder.
pub const UNSHRUNK: &str = "unshrunk.json";

/// A failure chosen to shrink: its chain number (the tags `shrink<k+1>-…`, `min<k+1>-a`), its
/// class and signature, its seed, its fault kinds with `--shrink-causes`, and its first run's
/// record, which the shrink starts from.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Chosen {
    pub(super) k: usize,
    pub(super) key: (String, String),
    pub(super) seed: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cause: Option<String>,
    pub(super) rec: Rec,
}

/// A shrink that ended: a failure's (by chain number) or an error kind's (by its place in the
/// list of kinds shrunk).
pub(super) enum Ended {
    Chain(usize, Box<Shrunk>),
    Error(usize, Box<ErrDone>),
}

/// The group a failure's shrink belongs to: its class's shrink group and its signature.
fn group_of(class: &str, sig: &str) -> Group {
    (
        crate::advice::shrink_group(class).to_string(),
        sig.to_string(),
    )
}

/// Each failure's shrink state: `done` when every shrink of its group ended, `shrinking` (or
/// `pending` with `--shrink-later`) while one has not, and `skipped` when none was chosen.
pub(super) fn states<T>(
    failures: &[Failure],
    chosen: &[Chosen],
    done: &[Option<T>],
    later: bool,
) -> Vec<&'static str> {
    use hydo_results::shrink_state as st;
    failures
        .iter()
        .map(|f| {
            // Milestone 400: a known finding is never shrunk
            if f.known.is_some() {
                return st::KNOWN;
            }
            let g = group_of(f.run.class.as_deref().unwrap_or(""), &f.signature);
            let mine: Vec<&Chosen> = chosen
                .iter()
                .filter(|c| group_of(&c.key.0, &c.key.1) == g)
                .collect();
            if mine.is_empty() {
                st::SKIPPED
            } else if mine
                .iter()
                .all(|c| done.get(c.k).is_some_and(|d| d.is_some()))
            {
                st::DONE
            } else if later {
                st::PENDING
            } else {
                st::SHRINKING
            }
        })
        .collect()
}

/// A new error kind chosen to shrink: its place in the list of kinds shrunk (the order of their
/// records in the stream), its signature, and the first run in which it was new.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct ErrChosen {
    pub(super) i: usize,
    pub(super) sig: String,
    pub(super) seed: i64,
    pub(super) schedule: String,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct UnshrunkFile {
    /// What the file is, for a person who opens it.
    #[serde(default)]
    note: String,
    #[serde(default)]
    shrinks: Vec<Chosen>,
    /// The new error kinds whose shrink has not ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    errors: Vec<ErrChosen>,
}

/// Write the shrinks that have not ended to `UNSHRUNK` (replaced at once), or remove the file
/// when every one ended.
pub(super) fn write_unshrunk<T, E>(
    out: &Path,
    chosen: &[Chosen],
    done: &[Option<T>],
    echosen: &[ErrChosen],
    edone: &[Option<E>],
) {
    let open = |d: Option<bool>| d != Some(true);
    let shrinks: Vec<Chosen> = chosen
        .iter()
        .filter(|c| open(done.get(c.k).map(|d| d.is_some())))
        .cloned()
        .collect();
    let errors: Vec<ErrChosen> = echosen
        .iter()
        .filter(|e| open(edone.get(e.i).map(|d| d.is_some())))
        .cloned()
        .collect();
    write_left(
        out,
        UnshrunkFile {
            shrinks,
            errors,
            ..UnshrunkFile::default()
        },
    );
}

fn write_left(out: &Path, mut f: UnshrunkFile) {
    let p = out.join(UNSHRUNK);
    if f.shrinks.is_empty() && f.errors.is_empty() {
        let _ = std::fs::remove_file(&p);
        return;
    }
    f.note = "the shrinks that have not ended; `hydo shrink <this folder> --problem N` shrinks \
              one problem, `--all` every one (Milestone 387)"
        .into();
    let tmp = out.join(format!("{UNSHRUNK}.tmp"));
    if let Ok(t) = serde_json::to_string_pretty(&f) {
        if std::fs::write(&tmp, t + "\n").is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

/// The shrinks of an exploration that have not ended (empty without the file).
fn unshrunk(dir: &Path) -> Result<UnshrunkFile, String> {
    let p = dir.join(UNSHRUNK);
    match std::fs::read_to_string(&p) {
        Ok(t) => {
            serde_json::from_str::<UnshrunkFile>(&t).map_err(|e| format!("{}: {e}", p.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(UnshrunkFile::default()),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// A part's shrinks that have not ended, as JSON, for `hydo explore --merge` (Milestone 405):
/// the failures' (each with its chain number `k` and its seed) and the error kinds' (each with
/// its place `i` and its signature).
pub(crate) fn raw_unshrunk(dir: &Path) -> Result<(Vec<Value>, Vec<Value>), String> {
    let f = unshrunk(dir)?;
    let v = |x: Result<Value, serde_json::Error>| x.map_err(|e| e.to_string());
    Ok((
        f.shrinks
            .iter()
            .map(|c| v(serde_json::to_value(c)))
            .collect::<Result<_, _>>()?,
        f.errors
            .iter()
            .map(|e| v(serde_json::to_value(e)))
            .collect::<Result<_, _>>()?,
    ))
}

/// Write a merged exploration's `UNSHRUNK` from its parts' entries, renumbered by the merge
/// (Milestone 405), or remove it when nothing waits.
pub(crate) fn write_merged(
    out: &Path,
    shrinks: Vec<Value>,
    errors: Vec<Value>,
) -> Result<(), String> {
    let f = UnshrunkFile {
        shrinks: shrinks
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        errors: errors
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        ..UnshrunkFile::default()
    };
    write_left(out, f);
    Ok(())
}

/// A problem's group: its class's shrink group and its signature.
pub type Group = (String, String);

/// The groups whose shrinks have not ended, with their seeds.
pub fn unshrunk_groups(dir: &Path) -> Result<Vec<(Group, i64)>, String> {
    Ok(unshrunk(dir)?
        .shrinks
        .into_iter()
        .map(|c| (group_of(&c.key.0, &c.key.1), c.seed))
        .collect())
}

/// The new error kinds whose shrink has not ended, by signature.
pub fn unshrunk_errors(dir: &Path) -> Result<Vec<String>, String> {
    Ok(unshrunk(dir)?.errors.into_iter().map(|e| e.sig).collect())
}

/// What `hydo shrink` shrinks: the failures of these first runs, and the new error kinds.
#[derive(Clone, Debug, Default)]
pub struct ShrinkWhat {
    pub seeds: Vec<i64>,
    pub errors: bool,
    /// With `errors`: only these error kinds, by signature (Milestone 405: one shrink job per
    /// kind); empty: every kind that waits.
    pub kinds: Vec<String>,
}

/// `hydo shrink`'s answer: each shrink that ran, as (from seed, minimal schedule, shrink runs),
/// and each error kind's, as (signature, minimal schedule, shrink runs).
pub struct ShrinkOut {
    pub shrunk: Vec<(i64, String, u64)>,
    pub errors: Vec<(String, String, u64)>,
}

/// Shrink what `what` names of the exploration in `dir` (Milestone 387, `hydo shrink`), with
/// the explorer's own shrinker and the engine and options of the exploration's command line.
/// The minimal schedules go into the same folder.
pub fn shrink_main(dir: &Path, what: &ShrinkWhat, env: &Env) -> Result<ShrinkOut, String> {
    let doc_path = dir.join(hydo_results::EXPLORATION_DOC);
    let text = std::fs::read_to_string(&doc_path).map_err(|e| {
        format!(
            "{}: {e} (an exploration's folder has it)",
            doc_path.display()
        )
    })?;
    let doc: Exploration =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", doc_path.display()))?;
    let all = unshrunk(dir)?;
    let todo: Vec<Chosen> = all
        .shrinks
        .iter()
        .filter(|c| what.seeds.contains(&c.seed))
        .cloned()
        .collect();
    let etodo: Vec<ErrChosen> = if what.errors {
        all.errors
            .iter()
            .filter(|e| what.kinds.is_empty() || what.kinds.contains(&e.sig))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    if todo.is_empty() && etodo.is_empty() {
        return Err(format!(
            "{}: nothing of it waits for its shrink ({UNSHRUNK} lists what does)",
            dir.display()
        ));
    }
    // the exploration's own command line, with this folder as its output
    let mut argv = doc.config.argv.clone();
    let out = dir.display().to_string();
    match argv.iter().position(|x| x == "--out") {
        Some(i) if i + 1 < argv.len() => argv[i + 1] = out,
        _ => {
            argv.retain(|x| !x.starts_with("--out="));
            argv.push("--out".into());
            argv.push(out);
        }
    }
    let a = args::parse(&argv).map_err(|e| format!("the exploration's command line: {e}"))?;
    crate::JSON_END.store(!env.plain_end, std::sync::atomic::Ordering::Relaxed);
    let mut cx = setup(a, env);
    cx.argv = argv;
    let pool = make_pool(&cx);
    let (done, edone): (Vec<Shrunk>, Vec<ErrDone>) = std::thread::scope(|sc| {
        let pool = &pool;
        let cx = &cx;
        let hs: Vec<_> = todo
            .iter()
            .map(|c| {
                let c = c.clone();
                sc.spawn(move || shrink_violation(cx, pool, c.k, c.key, &c.rec, c.cause))
            })
            .collect();
        let es: Vec<_> = etodo
            .iter()
            .map(|e| {
                let e = e.clone();
                sc.spawn(move || shrink_errkind(cx, pool, &e))
            })
            .collect();
        (
            hs.into_iter()
                .map(|h| h.join().expect("a shrink"))
                .collect(),
            es.into_iter()
                .map(|h| h.join().expect("a shrink"))
                .collect(),
        )
    });
    pool.close();
    let added = Added {
        models: done.iter().map(|s| cx.shrink_model(s)).collect(),
        runs: done
            .iter()
            .flat_map(|s| s.log.iter().map(hydo_results::to_line))
            .collect(),
        eruns: edone
            .iter()
            .flat_map(|(_, _, log)| log.iter().map(hydo_results::to_line))
            .collect(),
        errors: edone
            .iter()
            .map(|(sig, es, _)| (sig.clone(), es.clone()))
            .collect(),
        consoles: Vec::new(),
    };
    let seeds: Vec<i64> = todo.iter().map(|c| c.seed).collect();
    let kinds: Vec<String> = etodo.iter().map(|e| e.sig.clone()).collect();
    write_back(dir, doc, all, added, &seeds, &kinds)?;
    Ok(ShrinkOut {
        shrunk: done
            .iter()
            .map(|s| {
                (
                    s.rec["from_seed"].as_i64().unwrap_or(0),
                    py_str(&s.rec["minimal"]),
                    s.rec["tries"].as_u64().unwrap_or(0),
                )
            })
            .collect(),
        errors: edone
            .iter()
            .map(|(sig, es, _)| (sig.clone(), es.minimal.clone(), es.tries))
            .collect(),
    })
}

/// What shrinks add to an exploration's folder: the shrinks' records, the lines of their runs and
/// of the error kinds' runs, the error kinds' shrinks, and the consoles of a copy of the folder
/// where they ran ([`fold_main`]).
struct Added {
    models: Vec<hydo_results::Shrink>,
    runs: Vec<String>,
    eruns: Vec<String>,
    errors: Vec<(String, hydo_results::ErrorShrink)>,
    consoles: Vec<PathBuf>,
}

/// Put what shrinks added into the folder: the stream, the document, report.md and `UNSHRUNK`.
/// `seeds` are the failures whose shrinks ended, and `kinds` the error kinds whose shrinks did.
///
/// The stream is written in the order one exploration writes it, whatever the order of the
/// calls (Milestone 405): its first runs and re-runs, the shrinks' runs chain by chain, the
/// error kinds' runs, the shrinks' records in the order of their first runs, and the end.
fn write_back(
    dir: &Path,
    mut doc: Exploration,
    all: UnshrunkFile,
    added: Added,
    seeds: &[i64],
    kinds: &[String],
) -> Result<(), String> {
    let doc_path = dir.join(hydo_results::EXPLORATION_DOC);
    let cons = dir.join("consoles");
    for c in &added.consoles {
        if let Some(name) = c.file_name() {
            let to = cons.join(name);
            if !to.exists() {
                crate::merge::copy_all(c, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            }
        }
    }
    // the document: the shrinks in the order of their first runs, as one exploration has them
    doc.shrinks.extend(added.models);
    let order = |doc: &Exploration, seed: i64| {
        doc.failures
            .iter()
            .position(|f| f.run.seed == Some(seed))
            .unwrap_or(usize::MAX)
    };
    let mut shrinks = std::mem::take(&mut doc.shrinks);
    shrinks.sort_by_key(|s| order(&doc, s.from_seed));
    doc.shrinks = shrinks;
    if let Some(ek) = doc.error_kinds.as_mut() {
        for (sig, es) in &added.errors {
            if let Some(k) = ek.kinds.iter_mut().find(|k| &k.signature == sig) {
                k.shrink = Some(es.clone());
            }
        }
    }
    // the stream
    let ev = dir.join(hydo_results::EVENTS);
    let old = std::fs::read_to_string(&ev).unwrap_or_default();
    let mut rest: Vec<String> = Vec::new();
    let mut chains: Vec<(usize, String)> = Vec::new();
    let mut eruns: Vec<String> = Vec::new();
    let mut end: Option<String> = None;
    let sort_chain = |l: String, chains: &mut Vec<(usize, String)>| {
        let v: serde_json::Value = serde_json::from_str(&l).unwrap_or_default();
        let tag = v.get("tag").and_then(Value::as_str).unwrap_or("");
        let k = crate::merge::chain_of(tag)
            .map(|c| c.0)
            .unwrap_or(usize::MAX);
        chains.push((k, l));
    };
    for l in old.lines() {
        let v: serde_json::Value = serde_json::from_str(l).unwrap_or_default();
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        let ro = v.get("role").and_then(Value::as_str).unwrap_or("");
        let l = format!("{l}\n");
        match (ty, ro) {
            ("end", _) => end = Some(l),
            ("shrink", _) => {}
            ("run", role::SHRINK | role::MINIMAL) => sort_chain(l, &mut chains),
            ("run", role::ERROR_SHRINK | role::ERROR_MINIMAL) => eruns.push(l),
            _ => rest.push(l),
        }
    }
    for l in added.runs {
        sort_chain(l, &mut chains);
    }
    eruns.extend(added.eruns);
    // the error kinds' runs in the order of the kinds (their place in the list of kinds)
    let all_kinds: Vec<String> = doc
        .error_kinds
        .as_ref()
        .map(|e| e.kinds.iter().map(|k| k.signature.clone()).collect())
        .unwrap_or_default();
    let kind_of = |l: &str| -> usize {
        let v: serde_json::Value = serde_json::from_str(l).unwrap_or_default();
        let tag = v.get("tag").and_then(Value::as_str).unwrap_or("");
        all_kinds
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                tag.starts_with(&format!("errshrink-{s}-"))
                    || tag == format!("errmin-a-{s}")
                    || tag == format!("errmin-b-{s}")
            })
            .max_by_key(|(_, s)| s.len())
            .map(|(i, _)| i)
            .unwrap_or(usize::MAX)
    };
    let mut eruns: Vec<(usize, String)> = eruns.into_iter().map(|l| (kind_of(&l), l)).collect();
    // stable: a chain's runs keep their order
    chains.sort_by_key(|c| c.0);
    eruns.sort_by_key(|c| c.0);
    let mut text: String = rest.concat();
    for (_, l) in chains.into_iter().chain(eruns) {
        text.push_str(&l);
    }
    for m in &doc.shrinks {
        text.push_str(&hydo_results::to_line(m));
    }
    if let Some(e) = end {
        text.push_str(&e);
    }
    let tmp = dir.join(format!("{}.tmp", hydo_results::EVENTS));
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &ev).map_err(|e| format!("{}: {e}", ev.display()))?;
    let left = UnshrunkFile {
        shrinks: all
            .shrinks
            .into_iter()
            .filter(|c| !seeds.contains(&c.seed))
            .collect(),
        errors: all
            .errors
            .into_iter()
            .filter(|e| !kinds.contains(&e.sig))
            .collect(),
        ..UnshrunkFile::default()
    };
    use hydo_results::shrink_state as st;
    for f in doc.failures.iter_mut() {
        let g = group_of(f.run.class.as_deref().unwrap_or(""), &f.signature);
        if left
            .shrinks
            .iter()
            .any(|c| group_of(&c.key.0, &c.key.1) == g)
        {
            f.shrink_state = Some(st::PENDING.into());
        } else if doc
            .shrinks
            .iter()
            .any(|s| group_of(&s.class, &s.signature) == g)
        {
            f.shrink_state = Some(st::DONE.into());
            f.repro_command = None;
        }
    }
    hydo_results::write_document(&doc_path, &doc)
        .map_err(|e| format!("{}: {e}", doc_path.display()))?;
    let p = dir.join("report.md");
    let tmp = dir.join("report.md.tmp");
    std::fs::write(&tmp, md::report(&doc)).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))?;
    write_left(dir, left);
    Ok(())
}

/// `hydo shrink <explore dir> --fold DIR...` (Milestone 405): put into the exploration in `dir`
/// the shrinks that ran in copies of it, each copy shrunk apart (`hydo shrink <copy> --problem
/// N` on a machine of its own, the shrink jobs of explore.yml). A copy gives the shrinks of the
/// problems that wait in `dir`, their runs and their consoles; what it does not give stays
/// waiting. The stream is written in the order one exploration writes it, so the folder equals
/// one that shrank every problem in one call. It runs no VM.
pub fn fold_main(dir: &Path, from: &[PathBuf]) -> Result<ShrinkOut, String> {
    let read = |d: &Path| -> Result<Exploration, String> {
        let p = d.join(hydo_results::EXPLORATION_DOC);
        let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))
    };
    let doc = read(dir)?;
    let all = unshrunk(dir)?;
    let mut added = Added {
        models: Vec::new(),
        runs: Vec::new(),
        eruns: Vec::new(),
        errors: Vec::new(),
        consoles: Vec::new(),
    };
    let mut seeds: Vec<i64> = Vec::new();
    let mut out = ShrinkOut {
        shrunk: Vec::new(),
        errors: Vec::new(),
    };
    let esigs: Vec<String> = all.errors.iter().map(|e| e.sig.clone()).collect();
    let mut esdone: Vec<String> = Vec::new();
    for d in from {
        let c = read(d)?;
        let new: Vec<&hydo_results::Shrink> = c
            .shrinks
            .iter()
            .filter(|s| {
                all.shrinks.iter().any(|w| w.seed == s.from_seed) && !seeds.contains(&s.from_seed)
            })
            .collect();
        let enew: Vec<(String, hydo_results::ErrorShrink)> = c
            .error_kinds
            .iter()
            .flat_map(|e| e.kinds.iter())
            .filter(|k| esigs.contains(&k.signature) && !esdone.contains(&k.signature))
            .filter_map(|k| k.shrink.clone().map(|s| (k.signature.clone(), s)))
            .collect();
        if new.is_empty() && enew.is_empty() {
            eprintln!(
                "hydo shrink --fold: {} has no shrink of a problem that waits in {}",
                d.display(),
                dir.display()
            );
            continue;
        }
        let ev = d.join(hydo_results::EVENTS);
        let text = std::fs::read_to_string(&ev).map_err(|e| format!("{}: {e}", ev.display()))?;
        let mut tags: Vec<String> = Vec::new();
        for l in text.lines() {
            let v: serde_json::Value = serde_json::from_str(l).unwrap_or_default();
            if v.get("type").and_then(Value::as_str) != Some("run") {
                continue;
            }
            let ro = v.get("role").and_then(Value::as_str).unwrap_or("");
            let seed = v.get("seed").and_then(Value::as_i64);
            let tag = v
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let line = format!("{l}\n");
            if (ro == role::SHRINK || ro == role::MINIMAL)
                && new.iter().any(|s| Some(s.from_seed) == seed)
            {
                added.runs.push(line);
                tags.push(tag);
            } else if (ro == role::ERROR_SHRINK || ro == role::ERROR_MINIMAL)
                && enew.iter().any(|(sig, _)| {
                    tag.starts_with(&format!("errshrink-{sig}-"))
                        || tag == format!("errmin-a-{sig}")
                        || tag == format!("errmin-b-{sig}")
                })
            {
                added.eruns.push(line);
                tags.push(tag);
            }
        }
        // the consoles of those runs: `<tag>.<suffix>` files and folders
        if let Ok(rd) = std::fs::read_dir(d.join("consoles")) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let stem = name.split_once('.').map(|x| x.0).unwrap_or(&name);
                if tags.iter().any(|t| t == stem) {
                    added.consoles.push(e.path());
                }
            }
        }
        for s in new {
            seeds.push(s.from_seed);
            out.shrunk.push((s.from_seed, s.minimal.clone(), s.tries));
            added.models.push(s.clone());
        }
        for (sig, es) in enew {
            esdone.push(sig.clone());
            out.errors.push((sig.clone(), es.minimal.clone(), es.tries));
            added.errors.push((sig, es));
        }
    }
    if seeds.is_empty() && esdone.is_empty() {
        return Err(format!(
            "{}: no folder of --fold has a shrink of a problem that waits here ({UNSHRUNK} lists \
             them)",
            dir.display()
        ));
    }
    write_back(dir, doc, all, added, &seeds, &esdone)?;
    Ok(out)
}
