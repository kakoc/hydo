//! Milestone 530 (tentative number): from the fingerprint epoch 10, `hydo explore` with the
//! strategies `random` and `swarm` draws pauses, clock jumps and one-way network faults without
//! `--new-faults` (`hydo_image::EpochDefaults::explore_new_faults`, `run::new_faults_by_default`).
//!
//! - Bug campaign T explored ten apps whose `faults:` lists those kinds, and drew none of them
//!   (Milestone 521). Its clock findings came only from a second pass with `--new-faults`.
//! - An image of the epoch 9 or older draws every seed's schedule as before.
//! - An image of the epoch 10 draws what `--new-faults` draws, and `--no-new-faults` gives the
//!   schedules of before.
//!
//! The end-to-end test reads the epoch from a real arm64 image record, through the explorer's own
//! setup ([`hydo_explore::Drawer`]) on the scripted engine, which runs no VM.

use hydo_explore::args;
use hydo_explore::run::new_faults_by_default;
use hydo_explore::{Drawer, Env};
use std::io::Write;
use std::path::{Path, PathBuf};

fn a(extra: &[&str]) -> args::Args {
    let mut v: Vec<String> = ["--image", "i.img", "--out", "o", "--seeds", "1-40"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(extra.iter().map(|s| s.to_string()));
    args::parse(&v).unwrap()
}

#[test]
fn the_default_starts_at_the_epoch_10_for_random_and_swarm() {
    for e in 0..=9 {
        assert!(!new_faults_by_default(&a(&[]), e), "epoch {e}");
        assert!(
            !new_faults_by_default(&a(&["--strategy", "swarm"]), e),
            "epoch {e}"
        );
    }
    for e in [10, 11] {
        assert!(new_faults_by_default(&a(&[]), e), "epoch {e}");
        assert!(new_faults_by_default(&a(&["--strategy", "swarm"]), e));
        // the strategies that draw those kinds themselves need no default
        assert!(!new_faults_by_default(&a(&["--strategy", "process"]), e));
        assert!(!new_faults_by_default(&a(&["--strategy", "swarm-pos"]), e));
        // the old draw on request; the option itself is no default
        assert!(!new_faults_by_default(&a(&["--no-new-faults"]), e));
        assert!(!new_faults_by_default(&a(&["--new-faults"]), e));
    }
}

#[test]
fn both_options_are_refused_together() {
    let v: Vec<String> = [
        "--image",
        "i.img",
        "--out",
        "o",
        "--new-faults",
        "--no-new-faults",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        args::parse(&v).unwrap_err(),
        "argument --no-new-faults: not allowed with argument --new-faults"
    );
}

/// One newc archive, gzip-compressed, with the files given: an arm64 image as far as
/// `hydo_engine::image::image_record` reads one.
fn cpio_gz(path: &Path, files: &[(&str, &[u8])]) {
    let mut out = Vec::new();
    let mut entry = |name: &str, body: &[u8], mode: u32| {
        let namesize = name.len() + 1;
        let fields = [
            1,
            mode,
            0,
            0,
            1,
            0,
            body.len() as u32,
            0,
            0,
            0,
            0,
            namesize as u32,
            0,
        ];
        out.extend_from_slice(b"070701");
        for f in fields {
            out.extend_from_slice(format!("{f:08X}").as_bytes());
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(body);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    for (n, b) in files {
        entry(n, b, 0o100644);
    }
    entry("TRAILER!!!", b"", 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&out).unwrap();
    std::fs::write(path, gz.finish().unwrap()).unwrap();
}

/// An arm64 image whose record names `epoch`.
fn image(dir: &Path, epoch: u64) -> PathBuf {
    let rec = include_str!("../../../schema/examples/image/v1/image-arm64-netns.json")
        .replace("\"epoch\":1,", &format!("\"epoch\":{epoch},"));
    assert!(rec.contains(&format!("\"epoch\":{epoch},")));
    let p = dir.join(format!("e{epoch}-arm64.cpio.gz"));
    cpio_gz(&p, &[("etc/hydo/image.json", rec.as_bytes())]);
    assert_eq!(hydo_engine::image::image_epoch(&p).0, epoch);
    p
}

const MANIFEST: &str = r#"{"name": "app",
 "services": [{"name": "db", "cmd": "db", "ready": "true", "port": 5432},
              {"name": "web", "cmd": "web", "ready": "true", "port": 8080}],
 "workload": {"steps": 20, "run": "true"},
 "invariants": [{"id": "x", "cmd": "true"}],
 "faults": ["kill", "pause", "network", "oneway", "cut", "clock", "disk"]}
"#;

fn schedules(dir: &Path, img: &Path, extra: &[&str]) -> Vec<String> {
    let manifest = dir.join("hydo.yaml");
    std::fs::write(&manifest, MANIFEST).unwrap();
    let mut argv: Vec<String> = vec![
        "--backend".into(),
        "hvm".into(),
        "--image".into(),
        img.display().to_string(),
        "--manifest".into(),
        manifest.display().to_string(),
        "--out".into(),
        dir.join("out").display().to_string(),
        "--seeds".into(),
        "1-40".into(),
    ];
    argv.extend(extra.iter().map(|s| s.to_string()));
    let mut config = hydo_config::Config::default();
    // the scripted engine opens no image and starts no VM; this test starts it not at all
    config.pool.scripted_engine = Some(PathBuf::from("/nonexistent/scripted-engine"));
    config.paths.build = dir.to_path_buf();
    let env = Env {
        root: dir.to_path_buf(),
        cli: false,
        plain_end: false,
        config,
        memory_hint: None,
        first_report: None,
        first_run_done: None,
    };
    let d = Drawer::new(&argv, &env).unwrap();
    (1..=40).map(|sd| d.schedule(sd)).collect()
}

fn with_new_kinds(ss: &[String]) -> usize {
    ss.iter()
        .filter(|s| {
            s.split_whitespace()
                .any(|w| w.starts_with("P=") || w.starts_with("T=") || w.starts_with("O="))
        })
        .count()
}

#[test]
fn an_image_of_the_epoch_10_draws_every_listed_kind() {
    let dir = std::env::temp_dir().join(format!("hydo-explore-epoch-nf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (e9, e10) = (image(&dir, 9), image(&dir, 10));
    for strategy in ["random", "swarm"] {
        let st = ["--strategy", strategy];
        let old = schedules(&dir, &e9, &st);
        // the epoch 9 keeps every seed's schedule, with none of the three kinds
        assert_eq!(with_new_kinds(&old), 0, "{strategy}: {old:?}");
        let new = schedules(&dir, &e10, &st);
        // the epoch 10 draws what --new-faults drew at the epoch 9
        let given = schedules(&dir, &e9, &[&st[..], &["--new-faults"]].concat());
        assert_eq!(new, given, "{strategy}");
        assert!(with_new_kinds(&new) >= 10, "{strategy}: {new:?}");
        assert_ne!(new, old, "{strategy}");
        // --no-new-faults: the schedules of before
        let no = schedules(&dir, &e10, &[&st[..], &["--no-new-faults"]].concat());
        assert_eq!(no, old, "{strategy}");
    }
    // process draws those kinds itself, at every epoch, and the same schedules at both
    let st = ["--strategy", "process"];
    assert_eq!(schedules(&dir, &e9, &st), schedules(&dir, &e10, &st));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The line before the runs names the kinds that the epoch's default added, and the option that
/// leaves them out; with `--new-faults` itself it says nothing more.
#[test]
fn the_fault_space_line_names_the_option_that_leaves_them_out() {
    use hydo_explore::space::{Drawn, Space};
    let sp = Space::from_text(MANIFEST, None).unwrap();
    let by_default = Drawn {
        new_faults: true,
        new_faults_default: true,
        strategy: "random".into(),
        ..Drawn::default()
    };
    assert_eq!(
        sp.plain_with(&by_default),
        "hydo explore: the faults it draws: crashes, network faults, power cuts, disk faults, \
         pauses, clock jumps and one-way network faults (services: db, web). It draws pauses, \
         clock jumps and one-way network faults by default from the fingerprint epoch 10 on; \
         --no-new-faults leaves them out."
    );
    let given = sp.plain(true, "random");
    assert!(!given.contains("--no-new-faults"), "{given}");
    assert!(
        given.ends_with("one-way network faults (services: db, web)."),
        "{given}"
    );
}

/// Milestone 565 (tentative number): from the fingerprint epoch 12 every 4th seed of `random` is
/// a seed of races (`hydo_image::EpochDefaults::explore_races`, `run::races_every_of`): the
/// schedule of `--strategy races`. The other seeds keep their schedules, and `--races-every 0`
/// gives the schedules of before. An image of the epoch 11 draws so only with `--races-every`.
#[test]
fn an_image_of_the_epoch_12_looks_for_races_every_4th_seed() {
    let dir = std::env::temp_dir().join(format!("hydo-explore-epoch-rc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (e11, e12) = (image(&dir, 11), image(&dir, 12));
    let old = schedules(&dir, &e11, &[]);
    assert!(old.iter().all(|s| !s.contains(":slot,")), "{old:?}");
    let races = schedules(&dir, &e11, &["--strategy", "races"]);
    let new = schedules(&dir, &e12, &[]);
    for (i, s) in new.iter().enumerate() {
        let sd = i + 1;
        if sd % 4 == 0 {
            assert_eq!(s, &races[i], "seed {sd}");
            assert!(s.contains(":slot,"), "seed {sd}: {s}");
        } else {
            assert_eq!(s, &old[i], "seed {sd}");
        }
    }
    assert_eq!(schedules(&dir, &e12, &["--races-every", "0"]), old);
    assert_eq!(schedules(&dir, &e11, &["--races-every", "4"]), new);
    // the other strategies draw as before
    let st = ["--strategy", "swarm"];
    assert_eq!(schedules(&dir, &e11, &st), schedules(&dir, &e12, &st));
    let _ = std::fs::remove_dir_all(&dir);
}
