//! hydo-explore end to end on a scripted engine, against explore.py's recorded outputs.
//!
//! The scripted engine is this test binary itself: run with `HYDO_FAKE_ENGINE=1` it is the
//! explorer's scripted engine program (`HYDO_SCRIPTED_ENGINE`, `hydo_explore::scripted`, M145;
//! until M145 it stood in for `hvx-run sudo env ... hydo-hvx serve ...` and spoke the engine's
//! RUN/BRANCH protocol of shell images): READY, then a RESULT for every `<tag> <schedule>` line.
//! Every answer is a pure function of the schedule text (never of the tag or of the order of
//! requests), so two explorers that ask for the same schedules get the same answers. It is the port of `tests/fake_engine.py` (until M107;
//! `git show 2a58c4b:hydo/crates/hydo-explore/tests/fake_engine.py`), answer for answer.
//!
//! Each scenario runs hydo-explore with its options and compares its outputs file by file —
//! events.jsonl, exploration.json (the results format, M115), report.md and the printed summary
//! — with `tests/golden/fake/<scenario>/`, after normalising only what is not a function of the
//! schedules: the wall times (sweep_wall_s, runs_per_hour, total_wall_s, first_report_s,
//! stage1/2_wall_s, a stage-2 round's secs), the worker that ran a schedule and the worker count, the loaded hvx
//! module, and the output and scratch paths (`<out>`, `<dir>`). The goldens were explore.py's
//! outputs at commit 2a58c4b on fake_engine.py (recorded in M107); in M115 they were re-recorded
//! in the results format after hydo/crates/hydo-explore/examples/legacy_check.rs found every
//! value of the old files of all 18 scenarios in the new ones (docs/HISTORY.md, Milestone 115),
//! and report.md and the printed summary unchanged. Files up to 4 KiB are kept verbatim; a longer one as its
//! digest (`<file>.sha256`: its SHA-256 and line count, then a hash per 32 lines, so a difference
//! is shown with the written lines of the first differing chunk). `tests/golden/fake/SOURCE.txt`
//! says how they were recorded.
//!
//! Every scenario exercises a path: generators with every option stream, the cf= probe, re-runs,
//! several shrink chains side by side, tick-jitter shrinking to tjx= lists, failed properties and
//! the liveness table, error-log kinds (new and known) and their shrinks, a composed plan's W=,
//! sweeps, the full and the adaptive freeze sweep, protocol and gRPC faults, one manual schedule
//! (the branching scenario went with `--branch` in M145).
//!
//! Needs cc (the property table compiles hydo_assert_report.c). Arguments: scenario names to run
//! (default all). `HYDO_BLESS=1` rewrites the goldens from the outputs (the reference since M107).
//! `HYDO_FAKE_EXPLORER="<program> [args]"` runs another explorer instead of hydo-explore (with 2
//! workers), and `HYDO_FAKE_ENGINE_BIN=<program>` another scripted engine instead of this one: how
//! the goldens were recorded (explore.py on fake_engine.py) and cross-checked (explore.py on this
//! engine, hydo-explore on fake_engine.py).

mod tmpdir;
use std::path::{Path, PathBuf};
use std::process::Command;
use tmpdir::TmpDir;

/// The image every scenario names (the scripted engine never opens it). Until M146 the scenarios
/// took the explorer's default, `explore-disk.img`; that default is gone (a shell-init image), and
/// the goldens were re-recorded once for the new name.
const IMAGE: [&str; 2] = ["--image", "scripted-disk.img"];

fn main() {
    if std::env::var_os("HYDO_FAKE_ENGINE").is_some_and(|v| v == "1") {
        engine::main();
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    // libtest's listing, as cargo-nextest asks for it (`--list --format terse`, and `--ignored`
    // for the ignored tests: none); nextest then runs one scenario as `--exact <name>`
    // (Milestone 171)
    if flag("--list") {
        if !flag("--ignored") {
            for (n, _) in SCENARIOS {
                println!("{n}: test");
            }
        }
        return;
    }
    let exact = flag("--exact");
    let only: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    let list: Vec<&(&str, &[&str])> = SCENARIOS
        .iter()
        .filter(|(n, _)| {
            only.is_empty()
                || only.iter().any(|o| {
                    if exact {
                        n == o
                    } else {
                        n.contains(o.as_str())
                    }
                })
        })
        .collect();
    let par = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 6);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let fails = std::sync::Mutex::new(Vec::<String>::new());
    println!("\nrunning {} scenarios", list.len());
    std::thread::scope(|sc| {
        for _ in 0..par.min(list.len().max(1)) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some((name, args)) = list.get(i) else {
                    break;
                };
                match std::panic::catch_unwind(|| scenario(name, args)) {
                    Ok(()) => println!("test {name} ... ok"),
                    Err(e) => {
                        let msg = e
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_default();
                        println!("test {name} ... FAILED");
                        fails
                            .lock()
                            .unwrap()
                            .push(format!("---- {name} ----\n{msg}"));
                    }
                }
            });
        }
    });
    let fails = fails.into_inner().unwrap();
    if fails.is_empty() {
        println!("\ntest result: ok. {} passed; 0 failed\n", list.len());
    } else {
        println!("\nfailures:\n\n{}\n", fails.join("\n\n"));
        println!(
            "test result: FAILED. {} passed; {} failed\n",
            list.len() - fails.len(),
            fails.len()
        );
        std::process::exit(101);
    }
}

fn top() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("root")
}

fn scratch(name: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("hydo-explore-fake-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch");
    TmpDir::adopt(d.canonicalize().expect("scratch"))
}

fn engine_path() -> PathBuf {
    match std::env::var_os("HYDO_FAKE_ENGINE_BIN") {
        Some(p) => PathBuf::from(p),
        None => std::env::current_exe().expect("this test binary"),
    }
}

fn run(prog: &mut Command, dir: &Path, out: &Path) -> String {
    let o = prog
        .env("HYDO_FAKE_ENGINE", "1")
        .env("HYDO_SCRIPTED_ENGINE", engine_path())
        .env("HYDO_BUILD", dir)
        .env_remove("HYDO_EXPLORE_CACHE")
        .env_remove("HYDO_QUIET_FILE")
        .env_remove("HYDO_BLESS")
        .env(
            "HYDO_FAKE_HIST",
            if out.to_string_lossy().contains("hist") {
                "1"
            } else {
                ""
            },
        )
        .env(
            "HYDO_FAKE_KVM_TURNS",
            if out.to_string_lossy().contains("kvm_turns_") {
                "1"
            } else {
                ""
            },
        )
        .env(
            "HYDO_FAKE_STEER",
            if out.to_string_lossy().contains("steer_") {
                "1"
            } else {
                ""
            },
        )
        .env(
            "HYDO_FAKE_RESTART",
            if out.to_string_lossy().contains("restart_") {
                "1"
            } else {
                ""
            },
        )
        .env(
            "HYDO_FAKE_GUARD",
            if out.to_string_lossy().contains("guard_") {
                "1"
            } else {
                ""
            },
        )
        .current_dir(top())
        .output()
        .expect("run");
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "{:?} failed in {}:\n{}\n{}",
        prog,
        out.display(),
        stdout,
        String::from_utf8_lossy(&o.stderr)
    );
    stdout
}

fn norm(text: &str) -> String {
    // pretty JSON and report.md tables ("key": 1.5, | key | 1.5 |) and compact JSON ("key":1.5)
    let re = regex::Regex::new(
        r#"("?(?:sweep_wall_s|runs_per_hour|total_wall_s|first_report_s|stage1_wall_s|stage2_wall_s|workers|worker)"?(?:: | \| |:))[0-9.]+"#,
    )
    .unwrap();
    let t = re.replace_all(text, "${1}N").into_owned();
    // a stage-2 round's wall time (exploration.json freeze_sweep.rounds)
    let re2 = regex::Regex::new(r#"("failures": \d+,\s*"secs": )[0-9.]+"#).unwrap();
    let t = re2.replace_all(&t, "${1}N").into_owned();
    // the loaded hvx module of the machine the test runs on (absent on a Mac)
    let re3 = regex::Regex::new(r#",?\s*"module_srcversion": ?"[^"]*""#).unwrap();
    let t = re3.replace_all(&t, "").into_owned();
    // the CPU of the machine the test runs on
    let re4 = regex::Regex::new(r#",?\s*"host_cpu": ?\{[^}]*\}"#).unwrap();
    let t = re4.replace_all(&t, "").into_owned();
    // Milestone 339: how many runs an earlier run of their schedule answered depends on which
    // runs were in flight together (repeats_scenario checks them)
    let re5 = regex::Regex::new(r#",?\s*"repeats(?:_saved_s)?": ?[0-9.]+"#).unwrap();
    let t = re5.replace_all(&t, "").into_owned();
    let re6 = regex::Regex::new(r"(?m)^\| repeats(?:_saved_s)? \| [0-9.]+ \|\n").unwrap();
    re6.replace_all(&t, "").into_owned()
}

/// What an exploration writes (M115: the results format and report.md, its view for people;
/// with `--protocol-cover` also the walk's order, Milestone 257).
const FILES: [&str; 4] = [
    "events.jsonl",
    "exploration.json",
    "report.md",
    "protocol-cover.txt",
];

/// Above this a golden file is kept as its digest (`digest`).
const VERBATIM_MAX: usize = 4 * 1024;

/// Lines per chunk of a digest.
const DIGEST_CHUNK: usize = 32;

/// A long output's golden: `<sha256> <lines>`, then one line per chunk of DIGEST_CHUNK lines,
/// `<first line> <lines> <sha256 prefix>`, so a difference is placed within a chunk.
fn digest(t: &str) -> String {
    let lines: Vec<&str> = t.split_inclusive('\n').collect();
    let mut d = format!("{} {}\n", sha256_hex(t.as_bytes()), lines.len());
    for (i, ch) in lines.chunks(DIGEST_CHUNK).enumerate() {
        d.push_str(&format!(
            "{} {} {}\n",
            i * DIGEST_CHUNK + 1,
            ch.len(),
            &sha256_hex(ch.concat().as_bytes())[..16]
        ));
    }
    d
}

/// Where two digests first differ, with the output's lines of that chunk.
fn digest_diff(want: &str, now: &str, t: &str) -> String {
    let (w, n): (Vec<&str>, Vec<&str>) = (want.lines().collect(), now.lines().collect());
    let i = w
        .iter()
        .zip(&n)
        .skip(1)
        .position(|(a, b)| a != b)
        .map(|i| i + 1)
        .unwrap_or(w.len().min(n.len()));
    let count = |x: &[&str]| x[0].split(' ').nth(1).unwrap_or("?").to_string();
    let mut m = format!(
        "recorded {} lines, written {} lines, contents differ",
        count(&w),
        count(&n)
    );
    if let Some(c) = n.get(i) {
        let first: usize = c.split(' ').next().unwrap().parse().unwrap();
        m.push_str(&format!(
            "; the first differing chunk starts at line {first}:"
        ));
        for l in t.lines().skip(first - 1).take(DIGEST_CHUNK) {
            let l: String = l.chars().take(300).collect();
            m.push_str(&format!("\n    {l}"));
        }
    }
    m
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn bless() -> bool {
    std::env::var_os("HYDO_BLESS").is_some_and(|v| !v.is_empty() && v != "0")
}

fn scenario(name: &str, args: &[&str]) {
    if name == CACHE_SCENARIO {
        return cache_scenario();
    }
    if name == TIME_LIMIT_SCENARIO {
        return time_limit_scenario();
    }
    if name == MERGE_SCENARIO {
        return merge_scenario();
    }
    if name == MERGED_SHRINK_SCENARIO {
        return merged_shrink_scenario();
    }
    if name == UNRUN_PART_SCENARIO {
        return unrun_part_scenario();
    }
    if name == STOPPED_ENGINE_SCENARIO {
        return stopped_engine_scenario();
    }
    if name == REPEATS_SCENARIO {
        return repeats_scenario();
    }
    if name == RESTART_SCENARIO {
        return restart_scenario();
    }
    if name == GUARD_SCENARIO {
        return guard_scenario();
    }
    if name == SHRINK_LATER_SCENARIO {
        return shrink_later_scenario();
    }
    if name == ONE_RERUN_SCENARIO {
        return one_rerun_scenario();
    }
    if name == FIRST_RUN_SCENARIO {
        return first_run_scenario();
    }
    if name == SHRINK_STOP_SCENARIO {
        return shrink_stop_scenario();
    }
    if name == WITHOUT_SCENARIO {
        return without_scenario();
    }
    if name == KNOWN_SCENARIO {
        return known_scenario();
    }
    let dir = scratch(name);
    let out = dir.join("out");
    let mut cmd = match std::env::var("HYDO_FAKE_EXPLORER") {
        Ok(p) if !p.trim().is_empty() => {
            let w: Vec<&str> = p.split_whitespace().collect();
            let mut c = Command::new(w[0]);
            c.args(&w[1..])
                .args(args)
                .args(IMAGE)
                .args(["--workers", "2", "--out"]);
            c
        }
        _ => {
            let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
            c.args(args).args(IMAGE).args(["--workers", "3", "--out"]);
            c
        }
    };
    cmd.arg(&out);
    let stdout = run(&mut cmd, &dir, &out);
    let clean = |t: &str| {
        norm(
            &t.replace(&out.display().to_string(), "<out>")
                .replace(&dir.display().to_string(), "<dir>"),
        )
    };
    let gdir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden/fake")
        .join(name);
    let mut got: Vec<(String, String)> = Vec::new();
    for f in FILES {
        if let Ok(t) = std::fs::read_to_string(out.join(f)) {
            got.push((f.to_string(), clean(&t)));
        }
    }
    let last = clean(stdout.lines().last().unwrap_or(""));
    got.push(("summary.txt".into(), format!("{last}\n")));
    if bless() {
        let _ = std::fs::remove_dir_all(&gdir);
        std::fs::create_dir_all(&gdir).unwrap();
        for (f, t) in &got {
            if t.len() > VERBATIM_MAX {
                std::fs::write(gdir.join(format!("{f}.sha256")), digest(t)).unwrap();
            } else {
                std::fs::write(gdir.join(f), t).unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let mut diffs = Vec::new();
    let mut want_files: Vec<String> = std::fs::read_dir(&gdir)
        .unwrap_or_else(|e| panic!("{}: {e} (record with HYDO_BLESS=1)", gdir.display()))
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    want_files.sort();
    for (f, t) in &got {
        let verbatim = gdir.join(f);
        let hashed = gdir.join(format!("{f}.sha256"));
        want_files.retain(|w| w != f && *w != format!("{f}.sha256"));
        if let Ok(want) = std::fs::read_to_string(&verbatim) {
            if &want != t {
                let (la, lb): (Vec<&str>, Vec<&str>) =
                    (want.lines().collect(), t.lines().collect());
                let i = la
                    .iter()
                    .zip(&lb)
                    .position(|(x, y)| x != y)
                    .unwrap_or(la.len().min(lb.len()));
                diffs.push(format!(
                    "{f}: first difference at line {} ({} vs {} lines)\n  recorded:     {}\n  hydo-explore: {}",
                    i + 1,
                    la.len(),
                    lb.len(),
                    la.get(i).unwrap_or(&"<end>"),
                    lb.get(i).unwrap_or(&"<end>")
                ));
            }
        } else if let Ok(want) = std::fs::read_to_string(&hashed) {
            let now = digest(t);
            if want != now {
                diffs.push(format!("{f}: {}", digest_diff(&want, &now, t)));
            }
        } else {
            diffs.push(format!("{f}: written, but not recorded"));
        }
    }
    for w in want_files {
        diffs.push(format!("{w}: recorded, but not written"));
    }
    assert!(
        diffs.is_empty(),
        "scenario {name} ({}):\n{}",
        dir.display(),
        diffs.join("\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const KNOWN: &str = "hydo/crates/hydo-explore/tests/fixtures/known-errors.yaml";

const SCENARIOS: &[(&str, &[&str])] = &[
    (
        "stack_random_all_streams",
        &[
            "--seeds",
            "1-60",
            "--timing",
            "--new-faults",
            "--concurrency",
            "--more-faults",
            "--buggify",
            "--known-errors",
            KNOWN,
        ],
    ),
    // M225: several shrinks of one signature, each with other fault kinds
    (
        "stack_shrink_causes",
        &[
            "--seeds",
            "1-40",
            "--new-faults",
            "--more-faults",
            "--shrink-causes",
            "3",
        ],
    ),
    (
        "stack_swarm_pos_preempt",
        &[
            "--seeds",
            "1-50",
            "--strategy",
            "swarm-pos",
            "--preempt",
            "--durable-only",
            "--timing",
        ],
    ),
    (
        "stack_swarm_errors_fail",
        &[
            "--seeds",
            "1-40",
            "--strategy",
            "swarm",
            "--new-faults",
            "--errors",
            "fail",
            "--knob-rule",
            "any",
        ],
    ),
    (
        "stack_process_vcpus",
        &[
            "--seeds",
            "1-40",
            "--strategy",
            "process",
            "--vcpus",
            "2",
            "--turns",
            "--timing",
        ],
    ),
    ("stack_sweep_tail", &["--sweep", "tail"]),
    // M205: the turn-length search on a scripted boundary between q=18750 and q=18751
    (
        "turn_sweep",
        &[
            "--sweep",
            "turns",
            "--vcpus",
            "2",
            "--sweep-with",
            "disk=none dseed=8363 | run",
        ],
    ),
    // the KVM engine's turns of VM exits: drawn turn tokens, and the turn-length search with its
    // KVM range and resolution, on the scripted shape of nats-server's flaky test on KVM
    // (HYDO_FAKE_KVM_TURNS, set for the scenarios named kvm_turns_*)
    (
        "kvm_turns_explore",
        &[
            "--backend",
            "kvm",
            "--seeds",
            "1-40",
            "--vcpus",
            "2",
            "--turns",
        ],
    ),
    (
        "kvm_turns_sweep",
        &["--backend", "kvm", "--sweep", "turns", "--vcpus", "2"],
    ),
    // M209: the steered search on a scripted distance (HYDO-STEER records of fake.distance, the
    // failure at distance 0), and the same seeds without mutants (the plain exploration's
    // schedules in the search's bookkeeping)
    (
        "steer_sdk",
        &[
            "--seeds",
            "1-120",
            "--steer",
            "fake.distance",
            "--steer-stop",
        ],
    ),
    (
        "steer_random",
        &[
            "--seeds",
            "1-40",
            "--steer",
            "fake.distance",
            "--steer-mix",
            "0",
        ],
    ),
    (
        "stack_sweep_frontkill",
        &["--sweep", "frontkill", "--timing"],
    ),
    (
        "stack_manual",
        &["--schedule", "disk=cut dseed=0 | run C=4 R=everysec"],
    ),
    // a schedule without dseed= (or disk=), as `hydo run` takes it: until Milestone 192 the
    // explorer printed the result and then stopped with "no dseed=" and exit status 1
    ("stack_manual_no_dseed", &["--schedule", "disk=none | run"]),
    (
        "stack_manual_no_disk",
        &["--schedule", "| run C=4 R=everysec"],
    ),
    (
        "composed_plan",
        &[
            "--seeds",
            "1-40",
            "--manifest",
            "hydo/onboard/examples/redis-composed/hydo/hydo.yaml",
            "--strategy",
            "process",
        ],
    ),
    (
        "composed_plan_random",
        &[
            "--seeds",
            "1-30",
            "--manifest",
            "hydo/onboard/examples/redis-composed/hydo/hydo.yaml",
            "--new-faults",
        ],
    ),
    (
        "freeze_full_sweep",
        &[
            "--sweep",
            "freeze",
            "--manifest",
            "hydo/onboard/examples/redis/hydo-freeze.yaml",
            "--fc-steps",
            "8-9",
            "--fc-durs",
            "1000",
        ],
    ),
    (
        "freeze_adaptive",
        &[
            "--sweep",
            "freeze",
            "--fc-adaptive",
            "--manifest",
            "hydo/onboard/examples/redis/hydo-freeze.yaml",
            "--fc-steps",
            "7-9",
            "--fc-window",
            "4",
        ],
    ),
    (
        "freeze_call",
        &[
            "--seeds",
            "1-40",
            "--manifest",
            "hydo/onboard/examples/redis/hydo-freeze.yaml",
            "--freeze-call",
            "--strategy",
            "swarm",
        ],
    ),
    (
        "protocol_faults",
        &[
            "--seeds",
            "1-40",
            "--manifest",
            "hydo/onboard/examples/shop/hydo.yaml",
            "--protocol-faults",
            "--strategy",
            "process",
        ],
    ),
    (
        "protocol_cover",
        &[
            "--seeds",
            "1-30",
            "--manifest",
            "hydo/onboard/examples/shop/hydo.yaml",
            "--protocol-cover",
        ],
    ),
    (
        "protocol_sweep",
        &[
            "--sweep",
            "protocol",
            "--manifest",
            "hydo/onboard/examples/shop/hydo.yaml",
        ],
    ),
    (
        "grpc_faults",
        &[
            "--seeds",
            "1-40",
            "--manifest",
            "hydo/onboard/examples/stack-grpc/hydo.yaml",
            "--grpc-faults",
            "--protocol-faults",
        ],
    ),
    (
        "stack_hist_checks",
        &["--seeds", "1-30", "--strategy", "swarm", "--new-faults"],
    ),
    (
        "errors_manifest",
        &[
            "--seeds",
            "1-30",
            "--manifest",
            "hydo/onboard/examples/redis-errors/hydo/hydo.yaml",
            "--new-faults",
            "--errors-shrink",
            "2",
        ],
    ),
    // no golden: cache_scenario() checks the result cache's key instead
    (CACHE_SCENARIO, &[]),
    // no golden: time_limit_scenario() checks where the cut is
    (TIME_LIMIT_SCENARIO, &[]),
    // no golden: merge_scenario() compares a merged exploration with one exploration
    (MERGE_SCENARIO, &[]),
    // no golden: merged_shrink_scenario() compares the shrinks of a merged exploration with
    // one exploration's (Milestone 405)
    (MERGED_SHRINK_SCENARIO, &[]),
    // no golden: unrun_part_scenario() merges a part whose engine ran nothing (Milestone 405)
    (UNRUN_PART_SCENARIO, &[]),
    // no golden: stopped_engine_scenario() stops an engine during a run (Milestone 449)
    (STOPPED_ENGINE_SCENARIO, &[]),
    // no golden: repeats_scenario() compares an exploration with the same one in VMs only
    (REPEATS_SCENARIO, &[]),
    // no golden: restart_scenario() checks which errors are shrunk
    (RESTART_SCENARIO, &[]),
    // no golden: guard_scenario() checks a shrunk reaction delay and a left-out G=
    (GUARD_SCENARIO, &[]),
    // no golden: shrink_later_scenario() compares shrinks made later with shrinks made as the
    // exploration went (Milestone 387)
    (SHRINK_LATER_SCENARIO, &[]),
    // no golden: shrink_stop_scenario() stops an exploration after its first report
    (SHRINK_STOP_SCENARIO, &[]),
    // no golden: without_scenario() compares `--without corrupt` with the manifest's copy
    // without `corrupt` (Milestone 400)
    (WITHOUT_SCENARIO, &[]),
    // no golden: known_scenario() leaves a known finding unshrunk (Milestone 400)
    (KNOWN_SCENARIO, &[]),
    // no golden: one_rerun_scenario() compares one re-run per finding with `--repro-each`
    // (Milestone 450, tentative number)
    (ONE_RERUN_SCENARIO, &[]),
    // no golden: first_run_scenario() compares the exploration with and without `--first-run`
    // (Milestone 453, tentative number)
    (FIRST_RUN_SCENARIO, &[]),
];

const GUARD_SCENARIO: &str = "guard_shrinks_keep_the_cause";

/// Milestone 368. Two shrinks on the scripted engine's guard rules (HYDO_FAKE_GUARD):
///
/// - A reaction's delay is shrunk towards `+0` only while the violated check says the same. A
///   kill of redis 30 ms after the event loses the message in flight; earlier than 20 ms it
///   fails the same check with another cause (the NSQ trial's two windows, open item 184), so
///   its shrink keeps `+30`. A kill of mysql fails alike at every delay and shrinks to `+0`.
/// - A storage fault that the failure does not need is left out after the shrink's rounds, also
///   when halving a clock step used up their budget (the Typesense onboarding's seed 3), and the
///   minimal schedule's class is not `corrupted-files`.
fn guard_scenario() {
    let dir = scratch(GUARD_SCENARIO);
    let explore = |name: &str, args: &[&str]| -> serde_json::Value {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(args)
            .args(IMAGE)
            .args(["--workers", "3", "--out"])
            .arg(&out);
        run(&mut c, &dir, &out);
        let t = std::fs::read_to_string(out.join("exploration.json")).unwrap();
        serde_json::from_str(&t).unwrap()
    };
    let shrinks = |d: &serde_json::Value| -> Vec<(String, String, String)> {
        d["shrinks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["verdict"].as_str().unwrap_or("").to_string(),
                    s["minimal"].as_str().unwrap_or("").to_string(),
                    s["min_class"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect()
    };
    let a_of = |s: &str| -> String {
        s.split_whitespace()
            .find(|t| t.starts_with("A="))
            .unwrap_or("")
            .to_string()
    };
    let d = explore(
        "delays",
        &[
            "--reactive-at",
            "jobs.recv",
            "--react-delays",
            "30",
            "--react-actions",
            "kill-redis,kill-mysql",
            "--seeds",
            "1-2",
        ],
    );
    let s = shrinks(&d);
    let redis = s
        .iter()
        .find(|x| x.0.contains("[jobs.no-loss]"))
        .unwrap_or_else(|| panic!("no shrink of the kill of redis: {s:?}"));
    assert_eq!(a_of(&redis.1), "A=jobs.recv+30:kill-redis", "{redis:?}");
    let mysql = s
        .iter()
        .find(|x| x.0.contains("[jobs.at-most-once]"))
        .unwrap_or_else(|| panic!("no shrink of the kill of mysql: {s:?}"));
    assert_eq!(a_of(&mysql.1), "A=jobs.recv:kill-mysql", "{mysql:?}");
    // the shorter delays of the kill of redis ran and failed, and were not kept
    let ev = std::fs::read_to_string(dir.join("delays/events.jsonl")).unwrap();
    let refused = ev
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|r| {
            r["schedule"]
                .as_str()
                .is_some_and(|x| x.contains("A=jobs.recv:kill-redis"))
                && r["shrink"]["kept"] == serde_json::json!(false)
                && r["verdict"]["kind"] == serde_json::json!("violation")
        })
        .count();
    assert!(refused >= 1, "{ev}");

    let d = explore(
        "storage",
        &[
            "--seeds",
            "1-60",
            "--strategy",
            "process",
            "--storage-faults",
            "--new-faults",
            "--manifest",
            "hydo/onboard/examples/rauc/hydo.yaml",
        ],
    );
    let failed_with_g: Vec<String> = d["failures"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["run"]["schedule"].as_str())
        .filter(|x| x.contains(" G=") && x.contains(" T="))
        .map(str::to_string)
        .collect();
    assert!(
        !failed_with_g.is_empty(),
        "no failure with a G= beside its step back"
    );
    let s = shrinks(&d);
    assert!(!s.is_empty());
    for (v, m, class) in &s {
        assert!(!m.contains(" G="), "the shrink of {v} kept a G=: {m}");
        assert_ne!(class, "corrupted-files", "{m}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const CACHE_SCENARIO: &str = "cache_key_is_the_image_bytes";
const TIME_LIMIT_SCENARIO: &str = "time_limit_cuts_at_a_seed_boundary";
const MERGE_SCENARIO: &str = "merge_equals_one_exploration";
const MERGED_SHRINK_SCENARIO: &str = "merged_shrinks_equal_one_exploration";
const UNRUN_PART_SCENARIO: &str = "a_part_that_could_not_run_is_no_failure";
const STOPPED_ENGINE_SCENARIO: &str = "a_stopped_engine_ends_one_run_only";
const REPEATS_SCENARIO: &str = "repeats_take_the_earlier_result";
const RESTART_SCENARIO: &str = "restart_errors_are_shrunk";
const SHRINK_LATER_SCENARIO: &str = "shrink_later_equals_shrinking_as_it_goes";
const SHRINK_STOP_SCENARIO: &str = "a_stopped_exploration_keeps_its_report";
const WITHOUT_SCENARIO: &str = "without_equals_the_manifest_copy";
const KNOWN_SCENARIO: &str = "known_findings_are_neither_rerun_nor_shrunk";

/// Milestone 400: an exploration with `--known-findings` counts the failures of a finding that
/// `hydo/known-findings.yaml` names, and neither re-runs nor shrinks them. The stack's process
/// exploration finds several problems; the one whose shrink took the most runs is made known.
/// Then it has no re-run and no shrink, every other problem keeps its shrink and minimal
/// schedule, the report lists it as known, and the shrink runs it took are gone.
fn known_scenario() {
    let dir = scratch(KNOWN_SCENARIO);
    let garnet = "hydo/onboard/examples/garnet/hydo/hydo.yaml";
    for (case, man) in [("stack", None), ("garnet", Some(garnet))] {
        known_case(&dir, case, man);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// One exploration with and without its most costly shrink's finding known.
fn known_case(dir: &Path, case: &str, manifest: Option<&str>) {
    let mut args: Vec<&str> = vec![
        "--seeds",
        "1-40",
        "--strategy",
        "process",
        "--new-faults",
        "--more-faults",
    ];
    if let Some(m) = manifest {
        args.extend(["--manifest", m]);
    }
    let explore = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(format!("{case}-{name}"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(&args)
            .args(extra)
            .args(IMAGE)
            .args(["--workers", "3", "--out"])
            .arg(&out);
        run(&mut c, dir, &out);
        out
    };
    let doc = |out: &Path| -> hydo_results::Exploration {
        serde_json::from_str(&std::fs::read_to_string(out.join("exploration.json")).unwrap())
            .unwrap()
    };
    // the runs of each role in the event stream
    let roles = |out: &Path| -> std::collections::BTreeMap<String, usize> {
        let mut m = std::collections::BTreeMap::new();
        for l in std::fs::read_to_string(out.join("events.jsonl"))
            .unwrap()
            .lines()
        {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            if v["type"] == "run" {
                *m.entry(v["role"].as_str().unwrap_or("first").to_string())
                    .or_default() += 1;
            }
        }
        m
    };
    let before = explore("before", &[]);
    let d0 = doc(&before);
    // the problem whose shrink took the most candidate runs
    let sh = d0
        .shrinks
        .iter()
        .max_by_key(|s| s.tries)
        .expect("the scenario shrinks");
    let f0 = d0
        .failures
        .iter()
        .find(|f| f.signature == sh.signature)
        .expect("the shrunk failure");
    let (_, _, key) =
        hydo_explore::findkey::of_verdict(&f0.run.verdict.text, &f0.run.findings).unwrap();
    let kf = dir.join(format!("{case}-known-findings.yaml"));
    std::fs::write(
        &kf,
        format!("format: 1\naccepted:\n  - key: {key}\n    reason: \"the scenario's known bug\"\n"),
    )
    .unwrap();
    let after = explore("after", &["--known-findings", kf.to_str().unwrap()]);
    let d1 = doc(&after);
    assert_eq!(
        d0.failures.len(),
        d1.failures.len(),
        "every failure is counted"
    );
    let mine: Vec<&hydo_results::Failure> = d1
        .failures
        .iter()
        .filter(|f| f.known.as_ref().is_some_and(|k| k.key == key))
        .collect();
    let n_known = mine.len();
    assert!(n_known > 0);
    assert_eq!(d1.summary.known, Some(n_known as u64));
    for f in &mine {
        assert_eq!(f.shrink_state.as_deref(), Some("known"), "{}", f.signature);
        assert!(f.reproductions.is_empty());
        assert!(f.repro_command.is_some());
        assert_eq!(f.known.as_ref().unwrap().reason, "the scenario's known bug");
    }
    assert!(
        !d1.shrinks.iter().any(|s| s.signature == sh.signature),
        "the known finding was shrunk"
    );
    // every other problem: its shrink as before
    let others = |d: &hydo_results::Exploration| -> Vec<(String, String)> {
        d.shrinks
            .iter()
            .filter(|s| s.signature != sh.signature)
            .map(|s| (s.signature.clone(), s.minimal.clone()))
            .collect()
    };
    assert_eq!(others(&d0), others(&d1));
    let (r0, r1) = (roles(&before), roles(&after));
    let less = |k: &str| r0.get(k).copied().unwrap_or(0) - r1.get(k).copied().unwrap_or(0);
    assert_eq!(r0.get("first"), r1.get("first"), "the same first runs");
    // Milestone 450 (tentative number): before, only the key's failures that were not the same
    // finding as an earlier one were run again
    let rerun_before = d0
        .failures
        .iter()
        .filter(|f| {
            hydo_explore::findkey::of_verdict(&f.run.verdict.text, &f.run.findings)
                .is_some_and(|(_, _, k)| k == key)
                && !f.reproductions.is_empty()
        })
        .count();
    assert!(rerun_before >= 1);
    assert_eq!(less("rerun"), rerun_before, "{r0:?} {r1:?}");
    assert!(less("shrink") > 0 && less("minimal") > 0, "{r0:?} {r1:?}");
    let md = std::fs::read_to_string(after.join("report.md")).unwrap();
    assert!(md.contains("## Known findings, not shrunk"), "{md}");
    assert!(md.contains(&format!("### `{key}`")), "{md}");
    println!(
        "{KNOWN_SCENARIO} {case}: {key} ({}, its shrink tried {}): {n_known} failures known; runs before {r0:?}, after {r1:?}",
        sh.signature, sh.tries
    );
}

const ONE_RERUN_SCENARIO: &str = "one_rerun_per_finding";

/// Milestone 450 (tentative number): an exploration runs again one failure of each finding (its
/// finding key), not every failure. The stack's process exploration with and without
/// `--repro-each`: the same first runs, failures, verdicts and shrinks; fewer re-runs; each
/// failure not run again names an earlier failure of its finding that was run again and
/// repeated; the report says so.
fn one_rerun_scenario() {
    let dir = scratch(ONE_RERUN_SCENARIO);
    let explore = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args([
            "--seeds",
            "1-40",
            "--strategy",
            "process",
            "--new-faults",
            "--more-faults",
        ])
        .args(extra)
        .args(IMAGE)
        .args(["--workers", "3", "--out"])
        .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let doc = |out: &Path| -> hydo_results::Exploration {
        serde_json::from_str(&std::fs::read_to_string(out.join("exploration.json")).unwrap())
            .unwrap()
    };
    let one = explore("one", &[]);
    let each = explore("each", &["--repro-each"]);
    let (d1, de) = (doc(&one), doc(&each));
    let key = |f: &hydo_results::Failure| {
        hydo_explore::findkey::of_verdict(&f.run.verdict.text, &f.run.findings)
            .map(|x| x.2)
            .unwrap()
    };
    let runs = |d: &hydo_results::Exploration| -> Vec<(Option<i64>, String, String)> {
        d.failures
            .iter()
            .map(|f| {
                (
                    f.run.seed,
                    f.run.verdict.text.clone(),
                    f.run.fingerprints.fp.clone(),
                )
            })
            .collect()
    };
    assert_eq!(runs(&d1), runs(&de), "the same failures");
    let shrinks = |d: &hydo_results::Exploration| -> Vec<(String, String)> {
        d.shrinks
            .iter()
            .map(|s| (s.signature.clone(), s.minimal.clone()))
            .collect()
    };
    assert_eq!(shrinks(&d1), shrinks(&de), "the same shrinks");
    assert!(de.failures.iter().all(|f| f.same_as.is_none()));
    let same: Vec<&hydo_results::Failure> =
        d1.failures.iter().filter(|f| f.same_as.is_some()).collect();
    assert!(
        !same.is_empty(),
        "the scenario has failures of one finding: {:?}",
        d1.failures
            .iter()
            .map(|f| (f.run.seed, key(f), f.reproductions.len()))
            .collect::<Vec<_>>()
    );
    for f in &same {
        assert!(f.reproductions.is_empty() && f.reproduced);
        let e = d1
            .failures
            .iter()
            .find(|g| g.run.seed == f.same_as)
            .expect("the earlier failure");
        assert!(e.run.seed < f.run.seed && key(e) == key(f));
        // release 0.13.0's docs review: one re-run per finding and class, not per finding
        assert_eq!(
            e.run.class, f.run.class,
            "a failure stands only for its own class"
        );
        assert!(!e.reproductions.is_empty() && e.reproduced);
    }
    // every class of every finding has a failure that was run again
    let mut groups: std::collections::BTreeMap<(Option<String>, String), usize> =
        Default::default();
    for f in d1.failures.iter().filter(|f| f.known.is_none()) {
        let n = groups.entry((f.run.class.clone(), key(f))).or_default();
        *n += usize::from(!f.reproductions.is_empty());
    }
    assert!(groups.values().all(|n| *n >= 1), "{groups:?}");
    // the report counts the re-runs that ran, never a failure that was not run again
    let (n, replayed, repeated) = hydo_results::replay_counts(&d1.failures);
    assert_eq!(replayed, n - same.len());
    assert_eq!(repeated, replayed);
    let line = hydo_explore::md::summary_line(&d1);
    assert!(
        line.contains(&format!(r#""reproduced": {repeated}"#))
            && line.contains(&format!(r#""replayed": {replayed}"#)),
        "{line}"
    );
    let reruns = |out: &Path| {
        std::fs::read_to_string(out.join("events.jsonl"))
            .unwrap()
            .lines()
            .filter(|l| l.contains(r#""role":"rerun""#))
            .count()
    };
    assert_eq!(reruns(&each) - reruns(&one), same.len());
    let md = std::fs::read_to_string(one.join("report.md")).unwrap();
    assert!(
        md.contains("were not run again") || md.contains("was not run again"),
        "{md}"
    );
    println!(
        "{ONE_RERUN_SCENARIO}: {} failures, {} not run again; re-runs {} with --repro-each, {} without",
        d1.failures.len(),
        same.len(),
        reruns(&each),
        reruns(&one)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const FIRST_RUN_SCENARIO: &str = "first_run_on_the_first_worker";

/// Milestone 453 (tentative number): `--first-run S --first-out DIR` runs S on the first worker
/// that booted, before the exploration's schedules, and moves its files into DIR under the
/// names of `hydo run`'s. The exploration after it is the one without it: the same first runs,
/// failures, re-runs and shrinks, and no event or statistic of the first run.
fn first_run_scenario() {
    let dir = scratch(FIRST_RUN_SCENARIO);
    let explore = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(["--seeds", "1-20", "--strategy", "process", "--more-faults"])
            .args(extra)
            .args(IMAGE)
            .args(["--workers", "2", "--out"])
            .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let plain = explore("plain", &[]);
    let clean = dir.join("clean");
    let first = explore(
        "first",
        &[
            "--first-run",
            "disk=none | run",
            "--first-out",
            clean.to_str().unwrap(),
        ],
    );
    let doc = |out: &Path| -> hydo_results::Exploration {
        serde_json::from_str(&std::fs::read_to_string(out.join("exploration.json")).unwrap())
            .unwrap()
    };
    let (a, b) = (doc(&plain), doc(&first));
    let runs = |d: &hydo_results::Exploration| -> Vec<(Option<i64>, String, String, usize)> {
        d.failures
            .iter()
            .map(|f| {
                (
                    f.run.seed,
                    f.run.verdict.text.clone(),
                    f.run.fingerprints.fp.clone(),
                    f.reproductions.len(),
                )
            })
            .collect()
    };
    assert_eq!(runs(&a), runs(&b), "the same failures and re-runs");
    assert_eq!(a.summary.schedules, b.summary.schedules);
    let shrinks = |d: &hydo_results::Exploration| -> Vec<(String, String)> {
        d.shrinks
            .iter()
            .map(|s| (s.signature.clone(), s.minimal.clone()))
            .collect()
    };
    assert_eq!(shrinks(&a), shrinks(&b), "the same shrinks");
    // every run of the exploration, in its order, with its fingerprint
    let firsts = |out: &Path| -> Vec<String> {
        std::fs::read_to_string(out.join("events.jsonl"))
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| v["type"] == "run")
            .map(|v| format!("{} {} {}", v["tag"], v["role"], v["fingerprints"]["fp"]))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    assert_eq!(firsts(&plain), firsts(&first));
    // no event of the first run (the start record names the options, `--first-run` among them)
    let events = std::fs::read_to_string(first.join("events.jsonl")).unwrap();
    assert!(!events.contains(r#""tag":"first-run""#), "{events}");
    let stats = std::fs::read_to_string(first.join("stats.json")).unwrap();
    let st: serde_json::Value = serde_json::from_str(&stats).unwrap();
    let pst: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(plain.join("stats.json")).unwrap()).unwrap();
    assert_eq!(st["cost"]["runs"], pst["cost"]["runs"], "the runs counted");
    // the first run's folder: the console and the RESULT line under `hydo run`'s names
    assert!(clean.join("one.log").is_file());
    let elog = std::fs::read_to_string(clean.join("engine.log")).unwrap();
    assert!(elog.contains("\nRESULT one fp="), "{elog}");
    assert!(!std::fs::read_dir(first.join("consoles"))
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("first-run")));
    println!(
        "{FIRST_RUN_SCENARIO}: {} schedules, {} failures, the same with and without --first-run",
        b.summary.schedules,
        b.failures.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 400: the VictoriaMetrics example kept `explore-nocorrupt.yaml`, its manifest with
/// `corrupt` left out of `faults:`, for explorations without corrupted files (open item 158).
/// `hydo explore --without corrupt` on the manifest itself gives that copy's exploration, run for
/// run, shrink for shrink, file for file; only the command line differs.
fn without_scenario() {
    let dir = scratch(WITHOUT_SCENARIO);
    let vm = "hydo/onboard/examples/victoriametrics/hydo";
    let explore = |name: &str, manifest: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args([
            "--seeds",
            "1-40",
            "--strategy",
            "process",
            "--storage-faults",
            "--manifest",
            &format!("{vm}/{manifest}"),
        ])
        .args(extra)
        .args(IMAGE)
        .args(["--workers", "3", "--out"])
        .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let with = explore("without", "hydo.yaml", &["--without", "corrupt"]);
    let copy = explore("copy", "explore-nocorrupt.yaml", &[]);
    let plain = explore("plain", "hydo.yaml", &[]);
    let argv = regex::Regex::new(r#"\s*"--without",\s*"corrupt","#).unwrap();
    for f in ["exploration.json", "events.jsonl", "report.md"] {
        let clean = |out: &Path| {
            let t = std::fs::read_to_string(out.join(f)).unwrap();
            let t = argv.replace_all(&t, "").into_owned();
            norm(
                &t.replace(&out.display().to_string(), "<out>")
                    .replace("explore-nocorrupt.yaml", "hydo.yaml"),
            )
        };
        let (a, b) = (clean(&with), clean(&copy));
        if a != b {
            let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
            let i = la
                .iter()
                .zip(&lb)
                .position(|(x, y)| x != y)
                .unwrap_or(la.len().min(lb.len()));
            panic!(
                "{f}: --without corrupt differs from the copy at line {}:\n  without: {}\n  copy:    {}",
                i + 1,
                la.get(i).unwrap_or(&"<end>"),
                lb.get(i).unwrap_or(&"<end>")
            );
        }
    }
    // not vacuous: the manifest itself draws corrupted files with --storage-faults
    let ev = |out: &Path| std::fs::read_to_string(out.join("events.jsonl")).unwrap();
    assert!(!ev(&with).contains(" G="), "a G= with --without corrupt");
    assert!(ev(&plain).contains(" G="), "the manifest drew no G=");
    // the exploration's fault space names what it left out
    let fs = std::fs::read_to_string(with.join("fault-space.json")).unwrap();
    assert!(fs.contains(r#""without": ["corrupt"]"#), "{fs}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 339: an error of the system is shrunk like a violation, by its signature. On the
/// RAUC example's manifest the scripted engine ends a run whose service was killed for 3 steps
/// or more with `ERROR device restart failed`, and a run with a `G=` with `ERROR device restart
/// failed (its files were corrupted)`. The first is shrunk to its kill alone. The second is the
/// system's detection of the damage: it is shrunk only with `--shrink-detected-damage`, to its
/// `G=` alone.
fn restart_scenario() {
    let dir = scratch(RESTART_SCENARIO);
    let explore = |name: &str, extra: &[&str]| -> serde_json::Value {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args([
            "--seeds",
            "1-40",
            "--strategy",
            "process",
            "--storage-faults",
            "--manifest",
            "hydo/onboard/examples/rauc/hydo.yaml",
            "--known-errors",
            KNOWN,
            "--errors-shrink",
            "8",
        ])
        .args(extra)
        .args(IMAGE)
        .args(["--workers", "3", "--out"])
        .arg(&out);
        run(&mut c, &dir, &out);
        let t = std::fs::read_to_string(out.join("exploration.json")).unwrap();
        serde_json::from_str(&t).unwrap()
    };
    const DAMAGE: &str = "its files were corrupted";
    // the guest tokens of a schedule, without the composition
    let faults = |s: &str| -> Vec<String> {
        let g = s.split_once("| run").map(|x| x.1).unwrap_or("");
        g.split_whitespace()
            .filter(|t| !t.starts_with("W="))
            .map(str::to_string)
            .collect()
    };
    let shrinks = |d: &serde_json::Value| -> Vec<(String, String)> {
        d["shrinks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["verdict"].as_str().unwrap_or("").to_string(),
                    s["minimal"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect()
    };
    // the error kinds that were shrunk, each with the seed it was first new in
    let kinds = |d: &serde_json::Value| -> Vec<(String, i64, Option<String>)> {
        d["error_kinds"]["kinds"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|k| !k["shrink"].is_null())
                    .map(|k| {
                        (
                            k["signature"].as_str().unwrap_or("").to_string(),
                            k["first_new"]["seed"].as_i64().unwrap_or(0),
                            k["shrink"]["minimal"].as_str().map(str::to_string),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let damaged = |d: &serde_json::Value| -> Vec<i64> {
        d["failures"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| {
                f["run"]["verdict"]["text"]
                    .as_str()
                    .unwrap_or("")
                    .contains(DAMAGE)
            })
            .filter_map(|f| f["run"]["seed"].as_i64())
            .collect()
    };
    let d = explore("plain", &[]);
    let failed: Vec<String> = d["failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            f["run"]["verdict"]["text"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert!(
        failed
            .iter()
            .any(|v| v.contains("restart failed") && !v.contains(DAMAGE)),
        "{failed:?}"
    );
    assert!(failed.iter().any(|v| v.contains(DAMAGE)), "{failed:?}");
    let s = shrinks(&d);
    let restart = s
        .iter()
        .find(|(v, _)| v.contains("restart failed") && !v.contains(DAMAGE))
        .unwrap_or_else(|| panic!("no shrink of the restart: {s:?}"));
    let f = faults(&restart.1);
    assert!(
        f.len() == 1 && f[0].starts_with("K=device@") && f[0].ends_with("+3"),
        "{restart:?}"
    );
    assert!(!s.iter().any(|(v, _)| v.contains(DAMAGE)), "{s:?}");
    // an error kind first new in a run where the system detected the damage is not shrunk
    let (k, dmg) = (kinds(&d), damaged(&d));
    assert!(!k.is_empty(), "the scenario shrinks error kinds");
    for (sig, sd, _) in &k {
        assert!(!dmg.contains(sd), "{sig} of seed {sd} was shrunk");
    }
    // hydo explore --merge of four parts shrinks the same errors as one exploration
    let parts: Vec<PathBuf> = (1..=4)
        .map(|i| {
            explore(&format!("part{i}"), &["--shard", &format!("{i}/4")]);
            dir.join(format!("part{i}"))
        })
        .collect();
    let o = Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
        .arg("--merge")
        .args(&parts)
        .arg("--out")
        .arg(dir.join("merged"))
        .output()
        .expect("run");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let t = std::fs::read_to_string(dir.join("merged/exploration.json")).unwrap();
    let m: serde_json::Value = serde_json::from_str(&t).unwrap();
    assert_eq!(shrinks(&m), s, "the merged shrinks");
    assert_eq!(kinds(&m), k, "the merged error shrinks");
    let d = explore("damage", &["--shrink-detected-damage"]);
    let s = shrinks(&d);
    let damage = s
        .iter()
        .find(|(v, _)| v.contains(DAMAGE))
        .unwrap_or_else(|| panic!("no shrink of the detected damage: {s:?}"));
    let f = faults(&damage.1);
    assert!(f.len() == 1 && f[0].starts_with("G=device@"), "{damage:?}");
    // and the error kind of the system's own line about the damage
    let dmg = damaged(&d);
    assert!(
        kinds(&d).iter().any(|(_, sd, _)| dmg.contains(sd)),
        "{:?}",
        kinds(&d)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 339: a first run or a shrink candidate whose schedule the exploration already ran
/// takes the earlier run's result without a VM. The exploration gives the same records, file for
/// file, as with `--rerun-repeats`, which runs every one of them, and its summary counts the runs
/// answered so. Two explorations show it: one of the stack with shrinks of several signatures
/// and causes, error kinds and their shrinks, whose shrink candidates repeat; and one of a
/// project whose manifest allows clock steps only, where the random strategy draws
/// `disk=none dseed=0 | run` for every seed (the explorer writes `dseed=0` where the disk's seed
/// decides nothing).
fn repeats_scenario() {
    let dir = scratch(REPEATS_SCENARIO);
    let explore = |name: &str, args: &[&str], extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(args)
            .args(extra)
            .args(IMAGE)
            .args(["--workers", "3", "--out"])
            .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let summary = |out: &Path| -> serde_json::Value {
        let t = std::fs::read_to_string(out.join("exploration.json")).unwrap();
        serde_json::from_str::<serde_json::Value>(&t).unwrap()["summary"].clone()
    };
    let stack: &[&str] = &[
        "--seeds",
        "1-40",
        "--strategy",
        "process",
        "--new-faults",
        "--shrink-causes",
        "2",
        "--errors-shrink",
        "3",
        "--known-errors",
        KNOWN,
    ];
    // the option itself is in the recorded command line
    let opt = regex::Regex::new(r#"\s*"--rerun-repeats","#).unwrap();
    let opts = regex::Regex::new(r#"\s*"--(shrink-from-snapshots|check-continued)","#).unwrap();
    let clock: &[&str] = &[
        "--seeds",
        "1-40",
        "--manifest",
        "hydo/onboard/examples/avx2/hydo.yaml",
    ];
    for (name, args) in [("stack", stack), ("clock", clock)] {
        let once = explore(&format!("{name}-once"), args, &[]);
        let vms = explore(&format!("{name}-vms"), args, &["--rerun-repeats"]);
        let (s1, s2) = (summary(&once), summary(&vms));
        let n = s1["repeats"].as_u64().unwrap_or(0);
        assert!(s1["repeats_saved_s"].as_f64().unwrap_or(0.0) > 0.0, "{s1}");
        assert!(s2.get("repeats").is_none(), "--rerun-repeats: {s2}");
        if name == "stack" {
            assert!(n >= 10, "the shrinks repeat candidates: {s1}");
            assert!(s1["failures"].as_u64().unwrap_or(0) > 0, "{s1}");
        } else {
            // the 40 first runs are one schedule, all submitted at once: one VM ran it
            assert_eq!(n, 39, "{s1}");
        }
        for f in ["exploration.json", "events.jsonl", "report.md"] {
            let clean = |out: &Path| {
                let t = std::fs::read_to_string(out.join(f)).unwrap();
                let t = opt.replace_all(&t, "").into_owned();
                norm(&t.replace(&out.display().to_string(), "<out>"))
            };
            let (a, b) = (clean(&once), clean(&vms));
            if a != b {
                let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
                let i = la
                    .iter()
                    .zip(&lb)
                    .position(|(x, y)| x != y)
                    .unwrap_or(la.len().min(lb.len()));
                panic!(
                    "{name} {f}: the answered repeats differ from their runs at line {}:\n  answered: {}\n  in VMs:   {}",
                    i + 1,
                    la.get(i).unwrap_or(&"<end>"),
                    lb.get(i).unwrap_or(&"<end>")
                );
            }
        }
        // a repeat gets the earlier run's consoles under its own tag
        if name == "clock" {
            let a = std::fs::read(once.join("consoles/seed-1.log")).unwrap();
            let b = std::fs::read(once.join("consoles/seed-40.log")).unwrap();
            assert_eq!(a, b);
        }
        // Milestone 340: a worker that keeps no snapshots for shrinks (the scripted engine's)
        // runs every candidate from S1 with --shrink-from-snapshots and --check-continued, and
        // the exploration is the same file for file
        if name == "stack" {
            let snaps = explore(
                "stack-snaps",
                args,
                &["--shrink-from-snapshots", "--check-continued"],
            );
            for f in ["exploration.json", "events.jsonl", "report.md"] {
                let clean = |out: &Path, re: &regex::Regex| {
                    let t = std::fs::read_to_string(out.join(f)).unwrap();
                    let t = re.replace_all(&t, "").into_owned();
                    norm(&t.replace(&out.display().to_string(), "<out>"))
                };
                assert!(
                    clean(&once, &opts) == clean(&snaps, &opts),
                    "--shrink-from-snapshots changed {f}"
                );
            }
            assert!(!snaps.join("shrink-snapshots.json").exists());
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 387: the report before the shrinks. An exploration with `--shrink-later` reports
/// every failure with its failing run, its replay command and its shrink state, and shrinks
/// nothing; `hydo-explore shrink` (the engine of `hydo shrink`) then shrinks every problem that
/// waits, and the folder's exploration.json, events.jsonl and report.md are those of the same
/// exploration that shrank as it went, apart from the option on the command line.
fn shrink_later_scenario() {
    let dir = scratch(SHRINK_LATER_SCENARIO);
    let args: &[&str] = &[
        "--seeds",
        "1-40",
        "--new-faults",
        "--more-faults",
        "--shrink-causes",
        "3",
    ];
    let explore = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(args)
            .args(extra)
            .args(IMAGE)
            .args(["--workers", "3", "--out"])
            .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let now = explore("now", &[]);
    let later = explore("later", &["--shrink-later"]);
    let doc = |out: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(out.join("exploration.json")).unwrap())
            .unwrap()
    };
    let d = doc(&later);
    let fails = d["failures"].as_array().unwrap();
    assert!(!fails.is_empty(), "the scenario has failures");
    assert!(
        d["shrinks"].as_array().unwrap().is_empty(),
        "{}",
        d["shrinks"]
    );
    let mut pending = 0;
    for f in fails {
        let st = f["shrink_state"].as_str().unwrap();
        assert!(st == "pending" || st == "skipped", "{f}");
        if st == "pending" {
            pending += 1;
            let c = f["repro_command"].as_str().unwrap();
            assert!(c.contains(f["run"]["schedule"].as_str().unwrap()), "{c}");
        }
    }
    assert!(pending > 0, "some failures wait for their shrink");
    assert!(d["summary"]["first_report_s"].as_f64().is_some());
    assert!(later.join("unshrunk.json").is_file());
    let md = std::fs::read_to_string(later.join("report.md")).unwrap();
    assert!(md.contains("## Not shrunk yet"), "{md}");
    assert!(md.contains("- by hand: `hydo run"), "{md}");
    // every problem shrunk later
    let o = Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
        .arg("shrink")
        .arg(&later)
        .env("HYDO_FAKE_ENGINE", "1")
        .env("HYDO_SCRIPTED_ENGINE", engine_path())
        .env("HYDO_BUILD", &*dir)
        .env_remove("HYDO_EXPLORE_CACHE")
        .env_remove("HYDO_QUIET_FILE")
        .current_dir(top())
        .output()
        .expect("run");
    assert!(
        o.status.success(),
        "hydo-explore shrink: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(!later.join("unshrunk.json").exists());
    let opt = regex::Regex::new(r#"\s*"--shrink-later","#).unwrap();
    for f in ["exploration.json", "events.jsonl", "report.md"] {
        let clean = |out: &Path| {
            let t = std::fs::read_to_string(out.join(f)).unwrap();
            let t = opt.replace_all(&t, "").into_owned();
            norm(&t.replace(&out.display().to_string(), "<out>"))
        };
        let (a, b) = (clean(&now), clean(&later));
        if a != b {
            let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
            let i = la
                .iter()
                .zip(&lb)
                .position(|(x, y)| x != y)
                .unwrap_or(la.len().min(lb.len()));
            panic!(
                "{f}: shrunk later differs from shrunk as it went at line {}:\n  as it went: {}\n  later:      {}",
                i + 1,
                la.get(i).unwrap_or(&"<end>"),
                lb.get(i).unwrap_or(&"<end>")
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 387: an exploration stopped during its shrinks keeps its first report. The scripted
/// engine answers the shrinks' runs slowly (`HYDO_FAKE_SLOW_SHRINKS`), the explorer is killed
/// once exploration.json is there, and every failure is in the report with its failing run and
/// its replay command; `hydo-explore shrink` then shrinks them in the same folder.
fn shrink_stop_scenario() {
    let dir = scratch(SHRINK_STOP_SCENARIO);
    let out = dir.join("out");
    let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
    c.args(["--seeds", "1-30", "--new-faults", "--more-faults"])
        .args(IMAGE)
        .args(["--workers", "3", "--out"])
        .arg(&out)
        .env("HYDO_FAKE_ENGINE", "1")
        .env("HYDO_SCRIPTED_ENGINE", engine_path())
        .env("HYDO_FAKE_SLOW_SHRINKS", "1")
        .env("HYDO_BUILD", &*dir)
        .env_remove("HYDO_EXPLORE_CACHE")
        .env_remove("HYDO_QUIET_FILE")
        .current_dir(top())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = c.spawn().expect("spawn");
    let doc_path = out.join("exploration.json");
    // unshrunk.json is the first report's last file (after exploration.json and report.md)
    let last = out.join("unshrunk.json");
    let t0 = std::time::Instant::now();
    while !last.is_file() {
        assert!(t0.elapsed().as_secs() < 300, "no first report within 300 s");
        if let Ok(Some(st)) = child.try_wait() {
            panic!("the explorer ended before its first report: {st}");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().expect("kill");
    let _ = child.wait();
    let d: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&doc_path).unwrap()).unwrap();
    let fails = d["failures"].as_array().unwrap();
    assert!(!fails.is_empty(), "the scenario has failures");
    let shrinking: Vec<&serde_json::Value> = fails
        .iter()
        .filter(|f| f["shrink_state"] == "shrinking")
        .collect();
    assert!(!shrinking.is_empty(), "{fails:?}");
    for f in fails {
        if f["shrink_state"] != "done" {
            assert!(f["repro_command"].as_str().is_some(), "{f}");
        }
    }
    let md = std::fs::read_to_string(out.join("report.md")).unwrap();
    assert!(md.contains("## Not shrunk yet"), "{md}");
    // each problem once, with its first failing run
    for f in &shrinking {
        assert!(md.contains(f["signature"].as_str().unwrap()), "{md}");
    }
    assert!(out.join("unshrunk.json").is_file());
    let o = Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
        .arg("shrink")
        .arg(&out)
        .env("HYDO_FAKE_ENGINE", "1")
        .env("HYDO_SCRIPTED_ENGINE", engine_path())
        .env("HYDO_BUILD", &*dir)
        .env_remove("HYDO_EXPLORE_CACHE")
        .env_remove("HYDO_QUIET_FILE")
        .current_dir(top())
        .output()
        .expect("run");
    assert!(
        o.status.success(),
        "hydo-explore shrink: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let d: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&doc_path).unwrap()).unwrap();
    for f in d["failures"].as_array().unwrap() {
        let st = f["shrink_state"].as_str().unwrap();
        assert!(st == "done" || st == "skipped", "{f}");
    }
    assert!(!d["shrinks"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `hydo explore --merge` (Milestone 304): the parts of a seed range explored apart with
/// `--shard I/N` and merged give the exploration of the whole range, file for file
/// (exploration.json, events.jsonl and report.md), apart from the wall times, the workers and
/// the merge's own `shards`. The options exercise every merged part: failures and their re-runs,
/// shrinks of several signatures and of several causes of one (renumbered across parts), error
/// kinds and their shrinks, the property table and the liveness summary, and the flush-count
/// probe of `--more-faults`. A missing part leaves its seeds in `missing_seeds`, and parts of two
/// explorations are refused.
fn merge_scenario() {
    let dir = scratch(MERGE_SCENARIO);
    let opts = [
        "--seeds",
        "1-60",
        "--timing",
        "--new-faults",
        "--concurrency",
        "--more-faults",
        "--buggify",
        "--shrink-causes",
        "2",
        "--errors-shrink",
        "3",
        "--known-errors",
        KNOWN,
        // a limit the parts never reach (explore.yml gives every part one)
        "--time-limit",
        "3600",
    ];
    let explore = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(opts)
            .args(extra)
            .args(IMAGE)
            .args(["--workers", "3", "--out"])
            .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let merge = |parts: &[PathBuf], out: &str| -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
            .arg("--merge")
            .args(parts)
            .arg("--out")
            .arg(dir.join(out))
            .output()
            .expect("run")
    };
    let single = explore("single", &[]);
    let n = 7;
    let parts: Vec<PathBuf> = (1..=n)
        .map(|i| explore(&format!("part{i}"), &["--shard", &format!("{i}/{n}")]))
        .collect();
    // the parts in any order
    let mut shuffled = parts.clone();
    shuffled.reverse();
    let o = merge(&shuffled, "merged");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let merged = dir.join("merged");
    let clean = |out: &Path, t: &str| -> String {
        let t = t.replace(&out.display().to_string(), "<out>");
        let t = norm(&t.replace(&dir.display().to_string(), "<dir>"));
        // the merge's own record of its parts
        let re = regex::Regex::new(r#"(?s),\s*"shards": \[.*?\n  \]"#).unwrap();
        let t = re.replace_all(&t, "").into_owned();
        let re = regex::Regex::new(r"(?s)\n## Parts \(hydo explore --merge\)\n.*?\n\n## ").unwrap();
        re.replace_all(&t, "\n## ").into_owned()
    };
    for f in ["exploration.json", "events.jsonl", "report.md"] {
        let a = clean(&single, &std::fs::read_to_string(single.join(f)).unwrap());
        let b = clean(&merged, &std::fs::read_to_string(merged.join(f)).unwrap());
        if a != b {
            let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
            let i = la
                .iter()
                .zip(&lb)
                .position(|(x, y)| x != y)
                .unwrap_or(la.len().min(lb.len()));
            panic!(
                "{f}: the merge differs from one exploration at line {}:\n  one:    {}\n  merged: {}",
                i + 1,
                la.get(i).unwrap_or(&"<end>"),
                lb.get(i).unwrap_or(&"<end>")
            );
        }
    }
    stats_of_merge(&single, &merged, n);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(merged.join("exploration.json")).unwrap())
            .unwrap();
    assert_eq!(doc["shards"].as_array().unwrap().len(), n);
    assert_eq!(doc["shards"][0]["seeds"], "1-9");
    assert_eq!(doc["shards"][0]["index"], 1);
    assert_eq!(doc["shards"][0]["host_cpu"], doc["engine"]["host_cpu"]);
    assert!(doc.get("missing_seeds").is_none());
    assert!(
        doc["shrinks"].as_array().unwrap().len() >= 4,
        "the scenario shrinks several failures: {}",
        doc["shrinks"]
    );
    assert!(merged.join("consoles/seed-60.log").is_file());
    assert!(merged.join("consoles/min2-a.log").is_file());
    assert!(merged.join("parts/1/exploration.json").is_file());
    // a missing part: its seeds are named, the rest is merged
    let o = merge(&parts[..n - 1], "partial");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let doc: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("partial/exploration.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(doc["missing_seeds"], "53-60");
    assert_eq!(doc["config"]["seeds"], "1-60");
    // parts of two explorations
    let other = explore("other", &["--strategy", "swarm", "--shard", "1/7"]);
    let o = merge(&[parts[1].clone(), other], "refused");
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("not one exploration"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The options of the merged shrink scenarios: those of `merge_scenario` (failures of several
/// signatures and causes, error kinds and their shrinks).
const MERGED_SHRINK_OPTS: [&str; 15] = [
    "--seeds",
    "1-60",
    "--timing",
    "--new-faults",
    "--concurrency",
    "--more-faults",
    "--buggify",
    "--shrink-causes",
    "2",
    "--errors-shrink",
    "3",
    "--known-errors",
    KNOWN,
    "--time-limit",
    "3600",
];

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

/// `hydo-explore shrink` (the engine of `hydo shrink`) in the scripted engine's environment.
fn shrink_cmd(dir: &Path, args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
        .arg("shrink")
        .args(args)
        .env("HYDO_FAKE_ENGINE", "1")
        .env("HYDO_SCRIPTED_ENGINE", engine_path())
        .env("HYDO_BUILD", dir)
        .env_remove("HYDO_EXPLORE_CACHE")
        .env_remove("HYDO_QUIET_FILE")
        .current_dir(top())
        .output()
        .expect("run")
}

/// Milestone 405: one shrink per problem across the parts. The parts explored with `--shard I/N
/// --shrink-later` shrink nothing, and their merge lists each problem of the merged list once in
/// its `unshrunk.json`, with one exploration's chain numbers. Shrinking the merged folder, in one
/// call or problem by problem (each error kind apart) in copies of it whose shrinks are then
/// folded back (in any order),
/// gives the exploration of the whole range that shrank as it went: the same exploration.json,
/// events.jsonl and report.md, apart from the merge's own parts and the option on the command
/// line. Each problem's shrink ran once: the number of shrink runs is one exploration's.
fn merged_shrink_scenario() {
    let dir = scratch(MERGED_SHRINK_SCENARIO);
    let explore = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(MERGED_SHRINK_OPTS)
            .args(extra)
            .args(IMAGE)
            .args(["--workers", "3", "--out"])
            .arg(&out);
        run(&mut c, &dir, &out);
        out
    };
    let single = explore("single", &[]);
    let n = 7;
    let parts: Vec<PathBuf> = (1..=n)
        .map(|i| {
            explore(
                &format!("part{i}"),
                &["--shard", &format!("{i}/{n}"), "--shrink-later"],
            )
        })
        .collect();
    let merged = dir.join("merged");
    let o = Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
        .arg("--merge")
        .args(&parts)
        .arg("--out")
        .arg(&merged)
        .output()
        .expect("run");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let read = |d: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(d.join("exploration.json")).unwrap()).unwrap()
    };
    let m = read(&merged);
    assert!(m["shrinks"].as_array().unwrap().is_empty());
    let waiting: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(merged.join("unshrunk.json")).unwrap())
            .unwrap();
    let ws = waiting["shrinks"].as_array().unwrap();
    let one = read(&single);
    assert_eq!(
        ws.len(),
        one["shrinks"].as_array().unwrap().len(),
        "one shrink per problem of the merged list: {waiting}"
    );
    // the merged chain numbers are one exploration's
    for (k, c) in ws.iter().enumerate() {
        assert_eq!(c["k"], k, "{c}");
    }
    // (a) every problem in one call; (b) problem by problem in copies, folded back in reverse
    let all = dir.join("all");
    copy_tree(&merged, &all);
    let o = shrink_cmd(&dir, &[all.as_os_str()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let folded = dir.join("folded");
    copy_tree(&merged, &folded);
    let mut copies: Vec<PathBuf> = Vec::new();
    let mut jobs: Vec<Vec<String>> = ws
        .iter()
        .map(|c| vec!["--seed".to_string(), c["seed"].to_string()])
        .collect();
    // each error kind in a copy of its own, as explore.yml's shrink jobs do (`kind-<sig>`)
    for e in waiting["errors"].as_array().cloned().unwrap_or_default() {
        jobs.push(vec![
            "--kind".to_string(),
            e["sig"].as_str().unwrap().to_string(),
        ]);
    }
    assert!(
        jobs.len() >= 4,
        "the scenario shrinks several problems: {waiting}"
    );
    assert!(
        jobs.iter().filter(|j| j[0] == "--kind").count() >= 2,
        "the scenario shrinks several error kinds: {waiting}"
    );
    for (i, j) in jobs.iter().enumerate() {
        let c = dir.join(format!("copy{i}"));
        copy_tree(&merged, &c);
        let mut args: Vec<&std::ffi::OsStr> = vec![c.as_os_str()];
        args.extend(j.iter().map(std::ffi::OsStr::new));
        let o = shrink_cmd(&dir, &args);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        copies.push(c);
    }
    copies.reverse();
    let mut args: Vec<&std::ffi::OsStr> = vec![folded.as_os_str(), std::ffi::OsStr::new("--fold")];
    args.extend(copies.iter().map(|c| c.as_os_str()));
    let o = shrink_cmd(&dir, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!folded.join("unshrunk.json").exists());
    assert!(!all.join("unshrunk.json").exists());
    let opt = regex::Regex::new(r#"\s*"--shrink-later","#).unwrap();
    let clean = |out: &Path, t: &str| -> String {
        let t = opt.replace_all(t, "").into_owned();
        let t = t.replace(&out.display().to_string(), "<out>");
        let t = t.replace(&merged.display().to_string(), "<out>");
        let t = norm(&t.replace(&dir.display().to_string(), "<dir>"));
        let re = regex::Regex::new(r#"(?s),\s*"shards": \[.*?\n  \]"#).unwrap();
        let t = re.replace_all(&t, "").into_owned();
        let re = regex::Regex::new(r"(?s)\n## Parts \(hydo explore --merge\)\n.*?\n\n## ").unwrap();
        re.replace_all(&t, "\n## ").into_owned()
    };
    for got in [&all, &folded] {
        for f in ["exploration.json", "events.jsonl", "report.md"] {
            let a = clean(&single, &std::fs::read_to_string(single.join(f)).unwrap());
            let b = clean(got, &std::fs::read_to_string(got.join(f)).unwrap());
            if a != b {
                let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
                let i = la
                    .iter()
                    .zip(&lb)
                    .position(|(x, y)| x != y)
                    .unwrap_or(la.len().min(lb.len()));
                panic!(
                    "{}/{f}: the merged shrinks differ from one exploration at line {}:\n  one:    {}\n  merged: {}",
                    got.display(),
                    i + 1,
                    la.get(i).unwrap_or(&"<end>"),
                    lb.get(i).unwrap_or(&"<end>")
                );
            }
        }
        assert!(
            got.join("consoles/min2-a.log").is_file(),
            "{}",
            got.display()
        );
    }
    // the old way: each part shrinks its own copies of a problem (more shrink runs in all)
    let shrink_runs = |d: &Path| -> usize {
        std::fs::read_to_string(d.join("events.jsonl"))
            .unwrap()
            .lines()
            .filter(|l| l.contains(r#""role":"shrink""#))
            .count()
    };
    let own: usize = (1..=n)
        .map(|i| explore(&format!("own{i}"), &["--shard", &format!("{i}/{n}")]))
        .map(|p| shrink_runs(&p))
        .sum();
    let once = shrink_runs(&all);
    assert!(
        own > once,
        "the parts' own shrinks ran {own} runs, one per problem {once}"
    );
    println!("merged shrinks: {once} shrink runs once per problem, {own} when each part shrinks");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 405: a part whose engine never ran a schedule (every first run `ERROR worker`, as a
/// boot that ended in SPIN before S1) counts as not run. The scripted engine answers every run of
/// the part with an empty line (`HYDO_FAKE_NO_BOOT`); the merge leaves its runs out of the
/// failures, names its seeds in `unrun_seeds` and its reason in its `shards` entry.
fn unrun_part_scenario() {
    let dir = scratch(UNRUN_PART_SCENARIO);
    let part = |i: usize, no_boot: bool| -> PathBuf {
        let out = dir.join(format!("part{i}"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(["--seeds", "1-20", "--new-faults", "--no-shrink"])
            .args(["--shard", &format!("{i}/2")])
            .args(IMAGE)
            .args(["--workers", "2", "--out"])
            .arg(&out);
        if no_boot {
            c.env("HYDO_FAKE_NO_BOOT", "1");
        }
        run(&mut c, &dir, &out);
        out
    };
    let (a, b) = (part(1, false), part(2, true));
    let bd: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(b.join("exploration.json")).unwrap())
            .unwrap();
    assert!(
        bd["failures"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["run"]["verdict"]["text"]
                .as_str()
                .unwrap()
                .starts_with("ERROR worker")),
        "{}",
        bd["failures"]
    );
    let out = dir.join("merged");
    let o = Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
        .arg("--merge")
        .args([&a, &b])
        .arg("--out")
        .arg(&out)
        .output()
        .expect("run");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("could not run its seeds 11-20"), "{err}");
    let m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("exploration.json")).unwrap())
            .unwrap();
    assert_eq!(m["unrun_seeds"], "11-20");
    assert!(m.get("missing_seeds").is_none());
    assert_eq!(m["summary"]["schedules"], 10);
    for f in m["failures"].as_array().unwrap() {
        assert!(f["run"]["seed"].as_i64().unwrap() <= 10, "{f}");
        assert!(!f["run"]["verdict"]["text"]
            .as_str()
            .unwrap()
            .starts_with("ERROR worker"));
    }
    let sh = m["shards"].as_array().unwrap();
    assert_eq!(sh.len(), 2);
    assert!(sh[0].get("could_not_run").is_none());
    assert!(
        sh[1]["could_not_run"]
            .as_str()
            .unwrap()
            .contains("ERROR worker")
            && sh[1]["could_not_run"].as_str().unwrap().contains("SPIN"),
        "{}",
        sh[1]
    );
    let md = std::fs::read_to_string(out.join("report.md")).unwrap();
    assert!(md.contains("could not run a schedule"), "{md}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Milestone 449: a person stops an engine during a run (`kill <pid>`, as `engines.txt` says).
/// The exploration goes on: that run counts as the engine's error and does not go again, and a
/// new engine runs the other seeds. In campaign O such a stop ended the whole exploration of
/// Wiki.js on the Mac with exit status 141. The scripted engine stops itself with SIGTERM at
/// seed 3 once (`HYDO_FAKE_STOP_AT`, its marker file `HYDO_FAKE_STOP_ONCE`): a run of seed 3
/// again would pass, so the test also shows that it did not go again.
fn stopped_engine_scenario() {
    let dir = scratch(STOPPED_ENGINE_SCENARIO);
    let out = dir.join("out");
    let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
    c.args(["--seeds", "1-6", "--new-faults", "--no-shrink"])
        .args(IMAGE)
        .args(["--workers", "1", "--out"])
        .arg(&out)
        .env("HYDO_FAKE_STOP_AT", "seed-3")
        .env("HYDO_FAKE_STOP_ONCE", dir.join("stopped"));
    run(&mut c, &dir, &out);
    assert!(dir.join("stopped").exists(), "the engine stopped itself");
    let d: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("exploration.json")).unwrap())
            .unwrap();
    let verdicts: Vec<(i64, String)> = d["failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["run"]["seed"].as_i64().unwrap_or(0),
                f["run"]["verdict"]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect();
    assert!(
        verdicts
            .iter()
            .any(|(sd, v)| *sd == 3 && v.contains("the engine was stopped by signal 15")),
        "{verdicts:?}"
    );
    assert_eq!(d["summary"]["schedules"], 6, "{}", d["summary"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The statistics (Milestone 336): one exploration's `stats.json` counts its first runs, their
/// cost and the faults they drew; the merge of its parts gives the same curve, the same first
/// runs with what each showed first, and the same faults drawn, and records its parts' workers.
fn stats_of_merge(single: &Path, merged: &Path, parts: usize) {
    let read = |d: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(d.join("stats.json")).unwrap()).unwrap()
    };
    let (one, m) = (read(single), read(merged));
    assert_eq!(one["type"], "stats");
    assert_eq!(one["schedules"], 60);
    assert_eq!(one["runs"].as_array().unwrap().len(), 60);
    let measures = one["curve"]["measures"].as_array().unwrap();
    for x in ["fingerprints", "verdicts", "properties", "error_kinds"] {
        assert!(measures.iter().any(|v| v == x), "{x}: {measures:?}");
    }
    // the last point counts every first run's verdict and fingerprint
    let last = one["curve"]["points"].as_array().unwrap().last().unwrap();
    assert_eq!(last["runs"], 60);
    assert!(last["counts"]["verdicts"].as_u64().unwrap() >= 2, "{last}");
    assert!(!one["curve"]["judgement"].as_str().unwrap().is_empty());
    assert!(
        one["cost"]["runs"]["shrink"].as_u64().unwrap() > 0,
        "{}",
        one["cost"]
    );
    assert_eq!(one["cost"]["workers"].as_array().unwrap().len(), 3);
    assert!(one["cost"]["shrink_share"].as_f64().unwrap() > 0.0);
    assert!(one["estimate"]["fits"].as_array().unwrap().len() >= 4);
    // the faults drawn: the kinds of the schedules, with targets and steps
    let kinds = one["coverage"]["kinds"].as_array().unwrap();
    assert!(!kinds.is_empty());
    assert!(
        kinds
            .iter()
            .any(|k| !k["steps"].as_array().unwrap().is_empty()),
        "{kinds:?}"
    );
    // the merge: the same curve, keys and coverage as the exploration of the whole range
    assert_eq!(m["shards"], parts);
    assert_eq!(m["curve"], one["curve"]);
    let keys = |d: &serde_json::Value| -> Vec<serde_json::Value> {
        d["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let mut r = r.clone();
                let o = r.as_object_mut().unwrap();
                for k in ["vm_s", "job_s", "clock"] {
                    o.remove(k);
                }
                r
            })
            .collect()
    };
    assert_eq!(keys(&m), keys(&one));
    assert_eq!(m["coverage"], one["coverage"]);
    assert_eq!(m["cost"]["runs"]["first"], 60);
    let ws = m["cost"]["workers"].as_array().unwrap();
    assert_eq!(ws.len(), 3 * parts);
    assert_eq!(ws.last().unwrap()["part"], parts);
}

/// `--time-limit` (stage 2 of docs/design/ci.md, section 7.3) stops drawing first runs at a seed
/// boundary in seed order: the explored seeds are the first ones of the range, whatever runs were
/// in flight, and exploring exactly those seeds without a limit gives the same first runs.
fn time_limit_scenario() {
    let dir = scratch(TIME_LIMIT_SCENARIO);
    let explore = |n: u32, seeds: &str, limit: Option<&str>| -> (serde_json::Value, Vec<String>) {
        let out = dir.join(format!("out{n}"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_hydo-explore"));
        c.args(["--seeds", seeds])
            .args(IMAGE)
            .args(["--workers", "2", "--out"])
            .arg(&out);
        if let Some(l) = limit {
            c.args(["--time-limit", l]);
        }
        let o = c
            .env("HYDO_FAKE_ENGINE", "1")
            .env("HYDO_SCRIPTED_ENGINE", engine_path())
            .env("HYDO_BUILD", &dir)
            .env_remove("HYDO_EXPLORE_CACHE")
            .env_remove("HYDO_QUIET_FILE")
            .env_remove("HYDO_BLESS")
            .env("HYDO_FAKE_HIST", "")
            .current_dir(top())
            .output()
            .expect("run");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let t = std::fs::read_to_string(out.join("exploration.json")).expect("exploration.json");
        let doc: serde_json::Value = serde_json::from_str(&t).expect("json");
        let ev = std::fs::read_to_string(out.join("events.jsonl")).expect("events.jsonl");
        let first: Vec<String> = ev
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|r| r["type"] == "run" && r["role"] == "first")
            .map(|r| format!("{} {}", r["seed"], r["fingerprints"]["fp"]))
            .collect();
        (doc["summary"].clone(), first)
    };
    // a limit that has passed when the first run comes back
    let (s, first) = explore(1, "1-40", Some("0.000001"));
    let tl = &s["time_limit"];
    assert_eq!(tl["cut"], true, "{s}");
    assert_eq!(tl["planned"], 40);
    let n = tl["explored"].as_u64().unwrap();
    assert!(n < 40, "{s}");
    assert_eq!(s["schedules"], n);
    assert_eq!(first.len() as u64, n);
    for (i, f) in first.iter().enumerate() {
        assert!(
            f.starts_with(&format!("{} ", i + 1)),
            "seed order: {first:?}"
        );
    }
    if n > 0 {
        assert_eq!(tl["explored_seeds"], format!("1-{n}"));
        let (s2, again) = explore(2, &format!("1-{n}"), None);
        assert!(s2.get("time_limit").is_none());
        assert_eq!(again, first, "the same seeds give the same first runs");
    }
    // a limit the exploration never reaches
    let (s3, all) = explore(3, "1-6", Some("3600"));
    assert_eq!(s3["time_limit"]["cut"], false);
    assert_eq!(s3["time_limit"]["explored_seeds"], "1-6");
    assert_eq!(all.len(), 6);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The result cache (`HYDO_EXPLORE_CACHE`) answers a schedule only for the same image bytes
/// (docs/design/ci.md section 7.2): an exploration run twice is answered from the cache the second
/// time, and once the image at the same path has other bytes, nothing is.
fn cache_scenario() {
    let dir = scratch(CACHE_SCENARIO);
    let img = dir.join(IMAGE[1]);
    let cache = dir.join("cache.jsonl");
    let explore = |n: u32| -> serde_json::Value {
        let out = dir.join(format!("out{n}"));
        let o = Command::new(env!("CARGO_BIN_EXE_hydo-explore"))
            .args(["--seeds", "1-4"])
            .args(IMAGE)
            .args(["--workers", "1", "--out"])
            .arg(&out)
            .env("HYDO_FAKE_ENGINE", "1")
            .env("HYDO_SCRIPTED_ENGINE", engine_path())
            .env("HYDO_BUILD", &dir)
            .env("HYDO_EXPLORE_CACHE", &cache)
            .env_remove("HYDO_QUIET_FILE")
            .env_remove("HYDO_BLESS")
            .env("HYDO_FAKE_HIST", "")
            .current_dir(top())
            .output()
            .expect("run");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let t = std::fs::read_to_string(out.join("exploration.json")).expect("exploration.json");
        serde_json::from_str::<serde_json::Value>(&t).expect("json")["summary"]["cache_hits"]
            .clone()
    };
    std::fs::write(&img, b"the first image").unwrap();
    assert_eq!(explore(1), serde_json::Value::Null, "an empty cache");
    assert_eq!(explore(2), serde_json::json!(4), "the same image again");
    std::fs::write(&img, b"another image at the same path").unwrap();
    assert_eq!(
        explore(3),
        serde_json::Value::Null,
        "another image at the same path must not be answered from the cache"
    );
    assert_eq!(explore(4), serde_json::json!(4), "that image again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The scripted engine (fake_engine.py, ported line for line).
mod engine {
    use regex::Regex;
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, Write};
    use std::path::Path;

    const G: u64 = 0x9E37_79B9_7F4A_7C15;

    fn mix64(x: u64) -> u64 {
        let mut z = x.wrapping_add(G);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn h(text: &str, salt: &str) -> String {
        Sha256::digest(format!("{salt}{text}").as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn hx(s: &str) -> u64 {
        u64::from_str_radix(s, 16).unwrap()
    }

    /// A compiled pattern, compiled once per pattern (Python's `re` caches them too).
    fn re(p: &str) -> Regex {
        thread_local! {
            static C: std::cell::RefCell<std::collections::HashMap<String, Regex>> =
                std::cell::RefCell::default();
        }
        C.with(|c| {
            c.borrow_mut()
                .entry(p.to_string())
                .or_insert_with(|| Regex::new(p).unwrap())
                .clone()
        })
    }

    /// The tick delays a host part applies (tjx= or a seeded tj= over ticks 3..80).
    fn delays(host: &str) -> Option<Vec<(i64, i64)>> {
        if let Some(m) = re(r"tjx=(\S+)").captures(host) {
            return Some(
                m[1].split(',')
                    .map(|kd| {
                        let (k, d) = kd.split_once(':').unwrap();
                        (k.parse().unwrap(), d.parse().unwrap())
                    })
                    .collect(),
            );
        }
        let m = re(r"\btj=([0-9a-f]+)").captures(host)?;
        let g = |k: &str, d: i64| -> i64 {
            re(&format!(r"{k}=(\d+)"))
                .captures(host)
                .map(|c| c[1].parse().unwrap())
                .unwrap_or(d)
        };
        let seed = u128::from_str_radix(&m[1], 16).unwrap() as u64;
        let (pm, mx, lo, hi) = (
            g("tjpm", 10),
            g("tjmax", 500000),
            g("tjlo", 0),
            g("tjhi", 0),
        );
        let mut out = Vec::new();
        for k in 4.max(lo)..81 {
            if hi != 0 && k >= hi {
                break;
            }
            let x = mix64(seed.wrapping_add((k as u64).wrapping_mul(G)));
            if (x % 1000) < pm as u64 {
                out.push((k, 1 + ((x >> 16) % mx as u64) as i64));
            }
        }
        Some(out)
    }

    fn tok<'a>(guest: &'a str, k: &str) -> Option<&'a str> {
        let p = format!("{k}=");
        guest
            .split_whitespace()
            .find_map(|t| t.strip_prefix(p.as_str()))
    }

    fn fc_count(f: &str, step: i64) -> i64 {
        (40 - step) * 3 + (f.chars().count() % 5) as i64
    }

    fn nonempty(x: Option<&str>) -> Option<&str> {
        x.filter(|s| !s.is_empty())
    }

    fn after(s: &str, sep: char, i: usize) -> &str {
        s.split(sep).nth(i).unwrap()
    }

    pub fn answer(consoles: &Path, tag: &str, sched: &str) -> String {
        let (host, guest) = sched.split_once('|').unwrap();
        let mut lines = vec![format!("hydo-fake: run {sched}")];
        let mut rec_lines: Option<Vec<String>> = None;
        let secs = format!("{:.1}", 1.0 + (hx(&h(sched, "")[..4]) % 90) as f64 / 10.0);
        let mut extras = String::new();
        let d = delays(host);
        if let Some(d) = &d {
            extras.push_str(&format!(" tjk=3-80 tjn={}", d.len()));
        }
        if host.split_whitespace().any(|t| t == "cfn") {
            let mut e = std::io::stderr();
            let _ = writeln!(e, "FLUSHCUT {tag} target=0 flushes=37");
            let _ = e.flush();
        }
        let (k, n, c, m, r) = (
            tok(guest, "K"),
            tok(guest, "N"),
            tok(guest, "C"),
            tok(guest, "M"),
            tok(guest, "R"),
        );
        let (p, t, o, w, f, q, x) = (
            tok(guest, "P"),
            tok(guest, "T"),
            tok(guest, "O"),
            tok(guest, "W"),
            tok(guest, "F"),
            tok(guest, "Q"),
            tok(guest, "X"),
        );
        let hs: Vec<&str> = guest
            .split_whitespace()
            .filter_map(|t| t.strip_prefix("H="))
            .collect();
        let cf = re(r"\bcf=(\d+)").captures(host);
        let cut = c.is_some() || cf.is_some();
        let relaxed = !matches!(m, None | Some("1"))
            || !matches!(r, None | Some("always"))
            || guest.split_whitespace().any(|t| {
                let p2: String = t.chars().take(2).collect();
                ["A=", "S=", "D="].contains(&p2.as_str()) && !t.ends_with("=always")
            });
        let (kk, nn, pp, oo, ww, qq, xx) = (
            nonempty(k),
            nonempty(n),
            nonempty(p),
            nonempty(o),
            nonempty(w),
            nonempty(q),
            nonempty(x),
        );
        let dd = d.as_ref().filter(|v| !v.is_empty());
        let mut verdict = "HYDO-ORACLE: OK acked=30".to_string();
        if let Some(f) = f {
            let mm = re(r"^([a-z0-9_]+)([<>])([a-z0-9_]+)@(\d+)#(\d+)(?::([^:]*))?:(\d+)")
                .captures(f)
                .unwrap();
            let (svc, dr, peer) = (&mm[1], &mm[2], &mm[3]);
            let st: i64 = mm[4].parse().unwrap();
            let nfc: i64 = mm[5].parse().unwrap();
            let matched = mm.get(6).map(|x| x.as_str());
            let key = format!("{}{}", after(f, '@', 0), matched.unwrap_or(""));
            let plus = if matched.is_some_and(|s| !s.is_empty()) {
                3
            } else {
                0
            };
            if nfc == 0 {
                let cnt = fc_count(&key, st);
                lines.push(format!(
                    "hydo-fc: freeze never fired: {cnt} of 0 matching events after step {st}"
                ));
                for kk in 1..=cnt.min(50) {
                    let (a, b) = if dr == ">" {
                        ("req", "resp")
                    } else {
                        ("resp", "req")
                    };
                    lines.push(format!(
                        "hydo-fc-trace: {a}{kk} len=10 t={}",
                        1000 + st * 100 + kk * 7
                    ));
                    lines.push(format!(
                        "hydo-fc-trace: {b}{kk} len=12 t={}",
                        1003 + st * 100 + kk * 7
                    ));
                }
            } else {
                let word = if dr == ">" { "req" } else { "resp" };
                lines.push(format!(
                    "hydo-fc: FROZE {svc} at {word} #{nfc} ({word}{}, len 10)",
                    nfc + plus
                ));
                if (st == 8 || st == 9) && (20..=27).contains(&(nfc + plus)) {
                    verdict = format!("HYDO-ORACLE: VIOLATION frozen-{peer} order={st}");
                }
            }
        } else if host.contains("disk=lying") {
            let cn: i64 = match c {
                Some(s) if !s.is_empty() => s.parse().unwrap(),
                _ => 3,
            };
            verdict = format!("HYDO-ORACLE: VIOLATION lost acknowledged write order={cn}");
        } else if host.contains("disk=ioerr") && hx(&h(sched, "")[..2]).is_multiple_of(3) {
            verdict = "ERROR harness: guest did not finish (I/O error)".into();
        } else if cut && relaxed {
            let at = match c {
                Some(s) if !s.is_empty() => s.to_string(),
                _ => cf.as_ref().unwrap()[1].to_string(),
            };
            verdict = format!("HYDO-ORACLE: VIOLATION lost acknowledged write order={at}");
        } else if kk.is_some() && nn.is_some_and(|nv| nv.contains(after(kk.unwrap(), '@', 0))) {
            let kv = kk.unwrap();
            verdict = format!(
                "HYDO-ORACLE: VIOLATION duplicate in {} order={}",
                after(kv, '@', 0),
                after(after(kv, '@', 1), '+', 0)
            );
        } else if pp.is_some() && dd.is_some_and(|v| v.iter().any(|(k, _)| k % 5 == 1)) {
            verdict = format!(
                "HYDO-ORACLE: VIOLATION race between orders order={}",
                dd.unwrap().len()
            );
        } else if xx.is_some() && qq.is_some() {
            verdict = format!(
                "HYDO-ORACLE: VIOLATION front lost an order order={}",
                after(after(xx.unwrap(), '@', 1), '~', 0)
            );
        } else if ww.is_some_and(|wv| {
            re(r",p([2-9])").is_match(wv) && hx(&h(wv, "")[..2]).is_multiple_of(2)
        }) {
            verdict = format!(
                "HYDO-ORACLE: VIOLATION lost update key=k{}",
                hx(&h(ww.unwrap(), "")[2..4]) % 5
            );
        } else if !hs.is_empty()
            && hs
                .iter()
                .any(|x| x.contains("drop") || x.contains("status=503"))
        {
            verdict = format!(
                "HYDO-ORACLE: VIOLATION charged twice order={}",
                after(after(hs[0], '@', 1), '-', 0)
            );
        } else if oo.is_some_and(|ov| ov.contains("loss")) && kk.is_some() {
            verdict = format!(
                "HYDO-ORACLE: VIOLATION stale read order={}",
                after(after(oo.unwrap(), '@', 1), '-', 0)
            );
        }
        // the turn sweep's schedules (M205; dseed=8363, which no generator draws): the shape of
        // nats-server's flaky test on two vCPUs, passing with turns up to 18,700 branches
        if host.split_whitespace().any(|t| t == "dseed=8363") {
            if let Some(q) = re(r"\bq=(\d+)").captures(host) {
                let q: u64 = q[1].parse().unwrap();
                verdict = if q <= 18750 {
                    "HYDO-ORACLE: OK pass=2 of 2".into()
                } else {
                    "HYDO-ORACLE: VIOLATION [ats.test_passes] pass=1 fail=1 3 vs 2".into()
                };
            }
        }
        // the KVM turn scenarios (HYDO_FAKE_KVM_TURNS): nats-server's flaky test on the KVM
        // engine with two vCPUs (its RESULTS.md), which passes with turns of 3 and of 8 to 32
        // exits and fails otherwise, the default turns of 256 exits too
        if std::env::var("HYDO_FAKE_KVM_TURNS").is_ok_and(|v| !v.is_empty()) {
            let q: u64 = re(r"(?:^|\s)q=(\d+)")
                .captures(host)
                .map(|c| c[1].parse().unwrap())
                .unwrap_or(256);
            verdict = if q == 3 || (8..=32).contains(&q) {
                "HYDO-ORACLE: OK pass=2 of 2".into()
            } else {
                "HYDO-ORACLE: VIOLATION [ats.test_passes] pass=1 fail=1 3 vs 2".into()
            };
        }
        // the steered search's scenario (M209; HYDO_FAKE_STEER, set for the scenarios named
        // steer_*): a distance the guest reports in HYDO-STEER records, |K step - 17| + |K down
        // - 3| (40 without a K=), and the only failure is at distance 0
        if std::env::var("HYDO_FAKE_STEER").is_ok_and(|v| !v.is_empty()) {
            let dist = match kk {
                Some(kv) => {
                    let at: i64 = after(after(kv, '@', 1), '+', 0).parse().unwrap();
                    let down: i64 = after(kv, '+', 1).parse().unwrap_or(1);
                    (at - 17).abs() + (down - 3).abs()
                }
                None => 40,
            };
            lines.push(format!(
                "HYDO-STEER {{\"id\":\"fake.distance\",\"goal\":\"min\",\"v\":{dist},\"msg\":\"how far the kill is from the bug\"}}"
            ));
            verdict = if dist == 0 {
                "HYDO-ORACLE: VIOLATION killed in the window order=17".into()
            } else {
                "HYDO-ORACLE: OK acked=30".into()
            };
        }
        // the shrink guard's scenario (Milestone 368; HYDO_FAKE_GUARD, set for the scenarios
        // named guard_*). Only two things fail:
        // - a reaction's kill of redis or mysql loses a message; the check's output names the
        //   cause, and a kill of redis earlier than 20 ms after the event has another cause (the
        //   NSQ trial: a new queue that started empty) with the same verdict;
        // - a step back of the clock, alone: a G= beside it changes nothing.
        if std::env::var("HYDO_FAKE_GUARD").is_ok_and(|v| !v.is_empty()) {
            verdict = "HYDO-ORACLE: OK acked=30".into();
            if let Some(av) = nonempty(tok(guest, "A")) {
                let (head, action) = av.split_once(':').unwrap_or((av, ""));
                let ms: i64 = head
                    .split_once('+')
                    .and_then(|(_, d)| d.parse().ok())
                    .unwrap_or(0);
                let (id, why) = match action {
                    "kill-redis" if ms < 20 => ("no-loss", "the new queue started empty"),
                    "kill-redis" => ("no-loss", "the message in flight was lost"),
                    "kill-mysql" => ("at-most-once", "the message came twice"),
                    _ => ("", ""),
                };
                if !id.is_empty() {
                    verdict = format!(
                        "HYDO-ORACLE: VIOLATION [jobs.{id}] m1 was acknowledged and then lost"
                    );
                    lines.push(format!(
                        "HYDO-CHECK-OUT {{\"id\":\"jobs.{id}\",\"lines\":[\"{why}\"]}}"
                    ));
                }
            }
            if nonempty(t).is_some_and(|tv| after(tv, ':', 1).starts_with('-')) {
                verdict = "HYDO-ORACLE: VIOLATION [converge] the nodes hold other documents".into();
            }
        }
        // the restart scenario (Milestone 339; HYDO_FAKE_RESTART, set for the scenarios named
        // restart_*): a service whose files a G= damaged does not start again, as a system that
        // detects the damage refuses to; and a service killed for 3 steps or more does not start
        // again
        if std::env::var("HYDO_FAKE_RESTART").is_ok_and(|v| !v.is_empty()) {
            if let Some(gv) = nonempty(tok(guest, "G")) {
                verdict = format!(
                    "HYDO-ORACLE: ERROR {} restart failed (its files were corrupted)",
                    after(gv, '@', 0)
                );
            } else if let Some(kv) = kk {
                let down: i64 = after(kv, '+', 1).parse().unwrap_or(1);
                if down >= 3 {
                    verdict = format!("HYDO-ORACLE: ERROR {} restart failed", after(kv, '@', 0));
                }
            }
        }
        // properties: a failed always-property for clock jumps backwards, an eventually with a timing
        let ok_e = !oo.is_some_and(|ov| ov.contains("delay"));
        let el = 0.5 + (hx(&h(sched, "e")[..3]) % 300) as f64 / 100.0;
        lines.push(format!(
            "HYDO-ASSERT {{\"t\":\"eventually\",\"id\":\"orders.drained\",\"ok\":{},\"details\":{{\"elapsed_s\":\"{el:.2}\",\"out\":\"pending={}\"}}}}",
            if ok_e { "true" } else { "false" },
            hx(&h(sched, "o")[..2])
        ));
        if let Some(tv) = nonempty(t) {
            let dv = after(tv, ':', 1);
            if dv.starts_with('-') && dv.parse::<i64>().unwrap() < -3600 {
                lines.push(
                    "HYDO-ASSERT {\"t\":\"always\",\"id\":\"clock.monotonic\",\"ok\":false,\"details\":{}}"
                        .into(),
                );
            }
        }
        lines.push(format!(
            "HYDO-ASSERT {{\"t\":\"sometimes\",\"id\":\"retry.taken\",\"ok\":{}}}",
            if kk.is_some() { "true" } else { "false" }
        ));
        // the world's record of a `--protocol-cover` probe (Milestone 257): each request that an
        // H= token with a delay under 100 ms held, on the routes the shop example calls in each
        // of its 12 steps (a charge and an email every step, a refund at steps 3, 7 and 11)
        let mut wseq = 0;
        for step in 0..12i64 {
            for route in ["payments.charge", "payments.refund", "email.send"] {
                if route == "payments.refund" && step % 4 != 3 {
                    continue;
                }
                let d = hs.iter().find_map(|x| {
                    let (tgt, rest) = x.split_once('@')?;
                    let (win, rule) = rest.split_once(':')?;
                    let (a, b) = win.split_once('-')?;
                    let (a, b): (i64, i64) = (a.parse().ok()?, b.parse().ok()?);
                    let d: i64 = rule.strip_prefix("delay=")?.parse().ok()?;
                    let on =
                        tgt == route || route.strip_prefix(tgt).is_some_and(|r| r.starts_with('.'));
                    (on && a <= step && step < b && d < 100).then_some(d)
                });
                if let Some(d) = d {
                    wseq += 1;
                    lines.push(format!(
                        "hydo-world: {wseq} {route} ref=o{step} idem=k fx=1 ok+delay{d}"
                    ));
                }
            }
        }
        if wseq > 0 {
            lines.push("hydo-world: END".into());
        }
        // error logs: a kind in runs with a kill (new unless the list knows it), one before the workload
        let mut el_recs = Vec::new();
        if let Some(kv) = kk {
            let svc = after(kv, '@', 0);
            el_recs.push(format!(
                "HYDO-ERRLOG {{\"svc\":\"{svc}\",\"src\":\"log\",\"n\":2,\"at\":\"{}\",\"tpl\":\"connection to {svc} lost <n>\",\"ex\":\"connection to {svc} lost 3\"}}",
                after(after(kv, '@', 1), '+', 0)
            ));
        }
        if pp.is_some() {
            el_recs.push("HYDO-ERRLOG {\"svc\":\"app\",\"src\":\"log\",\"n\":1,\"at\":\"end\",\"tpl\":\"slow request <n> ms\",\"ex\":\"slow request 900 ms\"}".into());
        }
        el_recs.push("HYDO-ERRLOG {\"svc\":\"app\",\"src\":\"log\",\"n\":1,\"at\":\"s\",\"tpl\":\"config reloaded\",\"ex\":\"config reloaded\"}".into());
        // the restart scenario (Milestone 339): the line of a system that found its damaged files
        if std::env::var("HYDO_FAKE_RESTART").is_ok_and(|v| !v.is_empty()) {
            if let Some(gv) = nonempty(tok(guest, "G")) {
                el_recs.push(format!(
                    "HYDO-ERRLOG {{\"svc\":\"{}\",\"src\":\"log\",\"n\":1,\"at\":\"end\",\"tpl\":\"checksum mismatch in block <n>\",\"ex\":\"checksum mismatch in block 7\"}}",
                    after(gv, '@', 0)
                ));
            }
        }
        lines.extend(el_recs.iter().cloned());
        let hist = std::env::var("HYDO_FAKE_HIST").is_ok_and(|v| !v.is_empty());
        if hist {
            // a history check (hydo-history on the host)
            lines.push("HYDO-CHECK {\"id\":\"kv.lin\",\"type\":\"linearizable\",\"model\":\"register\",\"history\":\"kv\"}".into());
            let seen = if kk.is_some_and(|kv| kv.contains("redis")) {
                "nil"
            } else {
                "1"
            };
            let read = format!("1 ok read x {seen}");
            for (i, l) in [
                "0 invoke write x 1",
                "0 ok write x 1",
                "1 invoke read x",
                read.as_str(),
            ]
            .iter()
            .enumerate()
            {
                let mut it = l.splitn(3, ' ');
                let (p_, ty, rest) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
                lines.push(format!(
                    "HYDO-HIST kv {p_} {ty} {} {rest}",
                    (i + 1) * 1000000
                ));
            }
        }
        lines.push(format!(
            "HYDO-ERRLOG-SUM {{\"boot\":\"first\",\"steps\":30,\"lines\":{0},\"kinds\":{0},\"shown\":{0}}}",
            el_recs.len()
        ));
        if cut {
            rec_lines = Some(vec![
                format!("hydo-fake: recovery of {tag}"),
                "HYDO-ERRLOG-SUM {\"boot\":\"recovery\",\"steps\":30,\"lines\":0,\"kinds\":0,\"shown\":0}"
                    .into(),
                verdict.clone(),
            ]);
        } else {
            lines.push(verdict.clone());
        }
        // the real engines append to a reused tag's console; with a history check the scripted one
        // starts it afresh (explore.py reused shrink tags across representatives, docs/HISTORY.md M102)
        let mut opts = std::fs::OpenOptions::new();
        if hist {
            opts.write(true).create(true).truncate(true);
        } else {
            opts.append(true).create(true);
        }
        let mut fh = opts.open(consoles.join(format!("{tag}.log"))).unwrap();
        fh.write_all(format!("{}\r\n", lines.join("\r\n")).as_bytes())
            .unwrap();
        if let Some(rl) = rec_lines {
            let mut fh = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(consoles.join(format!("{tag}.recovery.log")))
                .unwrap();
            fh.write_all(format!("{}\n", rl.join("\n")).as_bytes())
                .unwrap();
        }
        format!(
            "RESULT {tag} fp={} wfp={} secs={secs}{extras} verdict={verdict}",
            &h(sched, "fp")[..16],
            &h(sched, "w")[..16]
        )
    }

    /// `serve <consoles>`: READY, then a RESULT for every `<tag> <schedule>` line until EOF;
    /// `one <consoles> <schedule>`: one RESULT (`hydo_explore::scripted`).
    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let consoles = Path::new(&args[1]);
        std::fs::create_dir_all(consoles).unwrap();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        if args[0] == "one" {
            writeln!(out, "{}", answer(consoles, "one", &args[2])).unwrap();
            return;
        }
        // Milestone 405: a boot that never reaches its snapshot, as RocketMQ's on one CPU model
        if std::env::var_os("HYDO_FAKE_NO_BOOT").is_some_and(|v| v == "1") {
            eprintln!("hydo-kvm: SPIN after 12695 stops without progress (before S1)");
            std::process::exit(1);
        }
        writeln!(out, "READY boot_secs=2.5").unwrap();
        out.flush().unwrap();
        let stdin = std::io::stdin();
        let mut buf = String::new();
        let mut rd = stdin.lock();
        loop {
            buf.clear();
            if rd.read_line(&mut buf).unwrap() == 0 {
                return;
            }
            let line = buf.strip_suffix('\n').unwrap_or(&buf);
            let (tag, sched) = line.split_once(' ').unwrap();
            // Milestone 449: an engine that a person stops during a run, once
            if let (Some(at), Some(once)) = (
                std::env::var_os("HYDO_FAKE_STOP_AT"),
                std::env::var_os("HYDO_FAKE_STOP_ONCE"),
            ) {
                if at == tag && !Path::new(&once).exists() {
                    std::fs::write(&once, "").unwrap();
                    // SAFETY: a signal to this process itself
                    unsafe {
                        libc::kill(libc::getpid(), libc::SIGTERM);
                    }
                    std::thread::sleep(std::time::Duration::from_secs(10));
                }
            }
            // Milestone 387: shrinks that take their time, so that a test stops the explorer
            // during them (the answer stays a function of the schedule)
            if std::env::var_os("HYDO_FAKE_SLOW_SHRINKS").is_some_and(|v| v == "1")
                && (tag.starts_with("shrink") || tag.starts_with("min"))
            {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            writeln!(out, "{}", answer(consoles, tag, sched)).unwrap();
            out.flush().unwrap();
        }
    }
}
