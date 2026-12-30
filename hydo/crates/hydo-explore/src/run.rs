//! The explorer's main flow (explore.py `main`, `branch_main`, `shrink`, `errlog_shrink`,
//! `write_report`): set up the fault space and the engine, run the first runs, re-run every
//! failure, shrink one failure per (class, signature) and every new error-log kind, write the
//! reports.
//!
//! The order of work is not explore.py's batches: a failure's re-runs and its shrink start as soon
//! as every earlier seed has finished (so the representative of each signature is the same first
//! failure as explore.py's), all shrinks run side by side, and a shrink round stops running its
//! candidates once the first one that keeps the failure is known. Every result is still a pure
//! function of its schedule, so the records, the shrink paths and the minimal schedules are
//! explore.py's; `tries` counts every candidate of a round, as explore.py did (a walk counts the
//! runs it decided on, Milestone 264), so shrink budgets
//! end at the same place.
//!
//! What it writes is the results format (hydo-results): `events.jsonl` as it runs (a start
//! record, every run, the shrinks, an end record), `exploration.json`, and report.md, a view of
//! exploration.json for people ([`crate::md`]). Since Milestone 387 it writes `exploration.json`,
//! report.md and stats.json once the first runs and the re-runs are done, before any shrink
//! ends, and again as each shrink ends; the shrinks' runs wait in the pool's last queue
//! ([`pool::Prio::Later`]), and [`shrinks`] keeps what an unended shrink starts from.

use crate::args::{self, Args};
use crate::compose;
use crate::cover;
use crate::errlog::{self, Known};
use crate::fc;
use crate::gen::{Backend, Ex};
use crate::md;
use crate::pool::{self, has_errlog, Host, Pool, Res};
use crate::py::{dumps_line, head, py_str, round1};
use crate::report::{self, assert_failures, same_outcome, sig_key, verdict_kind};
use crate::results::{self, Events};
use crate::sched::S;
use crate::space::{grpc_targets, Space};
use hydo_config::registry::HYDO_HVX_REUSE;
use hydo_engine::{hvm, hvx, BootSpec, ControlledEngine, CpuLevel, Engine, SnapshotStore};
use hydo_results::{
    role, Config, End, ErrorKinds, ErrorShrink, Exploration, ExplorationArtifacts, Failure, Image,
    Reproduction, Run, ShrinkStep, Start, Summary,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// The file in an exploration's folder with its fault space as JSON (Milestone 247).
pub const FAULT_SPACE: &str = "fault-space.json";

/// Where the explorer runs: the repository or release root (hydo/, hv/), whether it was
/// started by the `hydo` command (the reports' "by hand" lines then name `hydo run`), and the
/// configuration its program read at its start (M144: the images and the wrapper in
/// `config.paths`, the pool's quiet window and cache in `config.pool`, the engine in
/// `config.engine` and `config.env`).
#[derive(Clone, Debug)]
pub struct Env {
    pub root: PathBuf,
    pub cli: bool,
    /// The caller ends the output for a person (`hydo explore` in a terminal, Milestone 230): the
    /// summary line is not printed. The documents and report.md are written as always.
    pub plain_end: bool,
    pub config: hydo_config::Config,
    /// What the caller adds to a refusal for this machine's memory (Milestone 328: `hydo
    /// explore` names the running `hydo inspect` sessions, which each hold a guest's memory, and
    /// the line that stops them). None: nothing.
    pub memory_hint: Option<String>,
    /// Called once the first report is written (Milestone 387: after the first runs and the
    /// re-runs, before any shrink ends), with the exploration's folder: `hydo explore` in a
    /// terminal prints the problems found so far. None: nothing.
    pub first_report: Option<fn(&Path)>,
    /// Milestone 453 (tentative number): called after the run of `--first-run` with the folder
    /// `--first-out` (its files under the names of `hydo run`'s, and `engine.log`) and its
    /// result; `hydo explore` writes the folder's `result.json` as `hydo run` does. It answers
    /// whether the exploration goes on. None: it goes on when the run's verdict is OK.
    pub first_run_done: Option<fn(&Path, &crate::pool::Res) -> bool>,
}

pub mod shrinks;
pub use shrinks::shrink_main;

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    crate::exit_die_with(msg)
}

/// Everything the flow needs, set up once.
struct Cx {
    a: Args,
    ex: Ex,
    out: PathBuf,
    env: Env,
    image: String,
    build: PathBuf,
    ram_mib: i64,
    vcpus: i64,
    cpu: String,
    /// `guest.cpu_cache` of the image's manifest, or what an absent key meant at the image's
    /// epoch (M203, M204; hvx and KVM).
    cpu_cache: bool,
    /// The fingerprint epoch the image was built at (its record; M204).
    epoch: u64,
    hvm_kernel: Option<PathBuf>,
    /// `--backend kvm`: the KVM engine (hydo-kvm). Its schedules are drawn as the Mac engine's
    /// (the tokens both apply: no `cf=`, `pp=` or `xt*`; forced preemption points), its images are
    /// the x86_64 images hvx boots.
    kvm: bool,
    known: Option<Known>,
    /// `--known-findings FILE` (Milestone 400): the findings whose failures are neither re-run
    /// nor shrunk.
    known_findings: Option<hydo_manifest::known_findings::KnownFindings>,
    /// The explorer's command line (the results' configuration).
    argv: Vec<String>,
    /// events.jsonl (opened when the run starts).
    ev: Events,
    /// `--steer` / `--steer-match` (M209): where the value comes from and the goal given (by
    /// `--steer-goal` or the manifest's entry).
    steer: Option<(crate::steer::Source, Option<crate::steer::Goal>)>,
}

impl Cx {
    /// The image is an arm64 initramfs (the Mac engine), not an x86_64 disk.
    fn arm(&self) -> bool {
        self.ex.backend == Backend::Hvm && !self.kvm
    }

    fn hvm_dir(&self) -> PathBuf {
        self.env.root.join("hv").join("hvm").join("explore")
    }

    /// hvm_backend.resolve_image.
    fn hvm_image(&self) -> PathBuf {
        let p = Path::new(&self.image);
        if p.is_absolute() || p.exists() {
            abspath(p)
        } else {
            self.hvm_dir().join("out").join(&self.image)
        }
    }

    /// The fingerprint epoch the image was built at ([`hydo_engine::image::image_epoch`]): the
    /// x86_64 image in the build folder for hvx and KVM, the arm64 image for the Mac engine.
    fn image_epoch(&self) -> u64 {
        if self.arm() {
            hydo_engine::image::image_epoch(&self.hvm_image()).0
        } else {
            hydo_engine::image::image_epoch(&self.build.join(&self.image)).0
        }
    }

    fn hvm_default_kernel(&self) -> PathBuf {
        self.hvm_dir().join("out").join("Image-explore")
    }

    fn ram_args(&self) -> Vec<String> {
        if self.ram_mib == 1024 {
            vec![]
        } else {
            vec!["--ram-mib".into(), self.ram_mib.to_string()]
        }
    }

    /// explore.py `engine_args`.
    fn engine_args(&self) -> Vec<String> {
        let mut a = self.ram_args();
        if self.vcpus != 1 {
            a.push("--vcpus".into());
            a.push(self.vcpus.to_string());
        }
        if self.cpu == "v3" && (self.ex.backend == Backend::Hvx || self.kvm) {
            a.push("--cpu".into());
            a.push("v3".into());
        }
        if self.cpu_cache && (self.ex.backend == Backend::Hvx || self.kvm) {
            a.push("--cpu-cache".into());
            a.push("on".into());
        }
        // M205: recorded with the others (`hydo repro` and the result cache's key take it); the
        // engine gets it as HVX_TURN_MARGIN (make_pool)
        if let Some(tm) = self.a.turn_margin {
            a.push("--turn-margin".into());
            a.push(tm.to_string());
        }
        // Milestone 457 (tentative number): the KVM engine's portable fingerprints, recorded
        // with the others (`hydo repro` repeats the runs in this form, and the result cache keeps
        // them apart from the host's form); the engine reads HYDO_KVM_PORTABLE_FP itself, and
        // without it the image's epoch decides (Milestone 474, tentative number: on from 9)
        if self.kvm && hydo_engine::kvm::portable_at(&self.env.config.env, self.epoch) {
            a.extend(hydo_engine::kvm::PORTABLE_FP.map(String::from));
        }
        a
    }

    /// The vCPU options of `hydo run` that run a schedule as this exploration runs it (M205):
    /// `--vcpus N` and `--turn-margin N`, each followed by a space; empty for one vCPU.
    fn vcpu_words(&self) -> String {
        let mut w = String::new();
        if self.vcpus > 1 {
            w.push_str(&format!("--vcpus {} ", self.vcpus));
        }
        if let Some(tm) = self.a.turn_margin {
            w.push_str(&format!("--turn-margin {tm} "));
        }
        w
    }

    /// explore.py `by_hand`: the command line that runs one schedule: `hydo run` (M107 when
    /// started by the `hydo` command; always since M145, which deleted the engine program's plain
    /// `one` mode that the line named before).
    fn by_hand(&self, sched: &str) -> String {
        let img = if self.arm() {
            self.hvm_image()
        } else {
            self.build.join(&self.image)
        };
        // the KVM engine's runs are repeated on KVM (since 0.3.0; hvx's default would need the
        // module and sudo on a machine that has only /dev/kvm)
        let backend = if self.kvm { "--backend kvm " } else { "" };
        // M205: with the vCPU count and turn margin, so that the line runs the same schedule
        // (the turn lengths are in the schedule: q=)
        format!(
            "`hydo run {backend}{}--image {} \"{}\"`",
            self.vcpu_words(),
            img.display(),
            sched
        )
    }

    fn render(&self, s: &S) -> String {
        self.ex.render(s)
    }

    fn parse(&self, t: &str) -> S {
        self.ex.parse(t).unwrap_or_else(|e| {
            die(&format!(
                "hydo explore: cannot read the schedule {t:?}: {e}"
            ))
        })
    }

    /// The finding class of a schedule given by hand (`--schedule`). The engines take a schedule
    /// without `disk=` or `dseed=` (`disk=none | run`); the explorer's own reader does not. The
    /// seed never decides the class, so a missing value is read as the engines' default
    /// (`disk=none`, `dseed=0`), and a text that still cannot be read has no class. Until
    /// Milestone 192 the explorer printed the run's result and then stopped with "cannot read
    /// the schedule ...: no dseed=" and exit status 1.
    fn manual_class(&self, t: &str) -> Option<String> {
        let s = self.ex.parse(t).ok().or_else(|| {
            let (host, guest) = t.split_once('|')?;
            let mut h: Vec<&str> = host.split_whitespace().collect();
            if !h.iter().any(|w| w.starts_with("disk=")) {
                h.insert(0, "disk=none");
            }
            if !h.iter().any(|w| w.starts_with("dseed=")) {
                h.push("dseed=0");
            }
            self.ex.parse(&format!("{} |{guest}", h.join(" "))).ok()
        })?;
        Some(self.ex.finding_class(&s).to_string())
    }

    fn compose_meta(&self) -> Option<&Value> {
        self.ex
            .space
            .as_ref()
            .and_then(|s| s.compose.as_ref())
            .filter(|m| hydo_manifest::py::truthy(m))
    }
}

fn abspath(p: &Path) -> PathBuf {
    let base = if p.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir().unwrap_or_default()
    };
    let mut out = PathBuf::new();
    for c in base.join(p).components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The explorer's entry point: explore.py's command line; the exit status.
pub fn main_with(argv: &[String], env: &Env) -> i32 {
    // `--merge DIR... --out DIR` (Milestone 304): one exploration from parts, without a VM
    if let Some(rc) = crate::merge::main_if_asked(argv, env.plain_end) {
        return rc;
    }
    let a = match args::parse(argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}\nhydo explore: error: {e}", args::USAGE);
            return 2;
        }
    };
    // Milestone 328: a stop before the first schedule is a refusal (exit status 5)
    crate::EXPLORING.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::JSON_END.store(!env.plain_end, std::sync::atomic::Ordering::Relaxed);
    let mut cx = setup(a, env);
    cx.argv = argv.to_vec();
    let live = cx.a.live.then(|| cx.out.clone());
    let rc = run(cx);
    if let Some(dir) = live {
        eprintln!(
            "hydo explore: the live map stopped with the exploration; `hydo report --live {}` \
             serves it again",
            dir.display()
        );
    }
    rc
}

/// Schedules drawn as `hydo explore` draws them, and the shrinker's candidates of a schedule,
/// without running any (Milestone 298: `hydo compare-versions --seeds` runs each schedule on two
/// versions of the system and shrinks a difference instead of a failure). It reads the image's
/// fault space as the explorer does, from the explorer's command line (`--image` and the drawing
/// options); options that need a probe run (`--protocol-cover`, `--cf-range auto`) draw as if
/// the probe had found nothing.
pub struct Drawer {
    cx: Cx,
}

impl Drawer {
    /// The explorer's command line; Err for an option it does not take. A manifest it cannot
    /// read stops the program, as `hydo explore` does.
    pub fn new(argv: &[String], env: &Env) -> Result<Drawer, String> {
        let a = args::parse(argv)?;
        Ok(Drawer { cx: setup(a, env) })
    }

    /// The schedule of one seed.
    pub fn schedule(&self, seed: u64) -> String {
        let s = self
            .cx
            .ex
            .compose_seed(&self.cx.a.strategy, seed, self.cx.a.durable_only);
        self.cx.render(&s)
    }

    /// The shrinker's candidates of a schedule, simplest first; empty for a schedule the
    /// explorer's reader does not read.
    pub fn candidates(&self, schedule: &str) -> Vec<String> {
        match self.cx.ex.parse(schedule) {
            Ok(s) => self
                .cx
                .ex
                .candidates(&s, None)
                .iter()
                .map(|c| self.cx.render(c))
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn setup(a: Args, env: &Env) -> Cx {
    let mut known = errlog::load(a.known_errors.as_deref())
        .unwrap_or_else(|e| die(&format!("hydo explore: --known-errors: {e}")));
    if let Some(e) = &a.errors {
        known.unknown = e.clone();
    }
    if a.fc_adaptive && a.sweep.as_deref() != Some("freeze") {
        die("hydo explore: --fc-adaptive goes with --sweep freeze");
    }
    let kvm = a.backend == "kvm";
    let ex = Ex {
        backend: if a.backend == "hvm" || kvm {
            Backend::Hvm
        } else {
            Backend::Hvx
        },
        // the KVM engine has the image's disk and its tc, as hvx
        hvm_disk: kvm,
        hvm_tc: kvm,
        ..Ex::default()
    };
    let build = env.config.paths.build.clone();
    let mut cx = Cx {
        ex,
        out: PathBuf::from(&a.out),
        env: env.clone(),
        image: a.image.clone(),
        build,
        ram_mib: 1024,
        vcpus: 1,
        cpu: "v2".into(),
        cpu_cache: false,
        epoch: hydo_image::EPOCH,
        hvm_kernel: a.hvm_kernel.as_ref().map(PathBuf::from),
        kvm,
        known: Some(known),
        known_findings: None,
        argv: Vec::new(),
        ev: Events::none(),
        steer: None,
        a,
    };
    let mut a = cx.a.clone();
    // Milestone 400: the known findings, read before any VM
    if let Some(f) = &a.known_findings {
        let text = std::fs::read_to_string(f)
            .unwrap_or_else(|e| die(&format!("hydo explore: --known-findings {f}: {e}")));
        let kf = hydo_manifest::known_findings::parse(&text, f)
            .unwrap_or_else(|e| die(&format!("hydo explore: --known-findings: {}", e.message)));
        cx.known_findings = Some(kf);
    }
    // the scripted engine of the tests opens no image (`hydo explore --configs`' tests give it
    // stand-in arm64 images)
    if cx.arm() && cx.env.config.pool.scripted_engine.is_none() {
        let img = cx.hvm_image();
        cx.ex.hvm_disk = hvm::disk_for(&img).is_some();
        // explore.py stopped here with a traceback for a file that is not an arm64 initramfs
        cx.ex.hvm_tc = hvm::image_has_tc(&img).unwrap_or_else(|e| {
            die(&format!(
                "hydo: {}: not a hydo arm64 image ({e}; no etc/hydo/manifest.sh)",
                img.display()
            ))
        });
        // the kernel the image's record names (M155; before it, /etc/hydo/kernel, M99)
        let b = hydo_engine::image::boot_files(
            &img,
            &cx.hvm_default_kernel(),
            None,
            cx.hvm_kernel.as_deref(),
            &[],
        )
        .unwrap_or_else(|e| die(&format!("hydo: {e}")));
        if let Some(n) = &b.note {
            eprintln!("hydo: {n}");
        }
        if b.kernel != cx.hvm_default_kernel() {
            eprintln!(
                "guest kernel: {} (recorded in the image)",
                b.kernel.display()
            );
        }
        cx.hvm_kernel = Some(b.kernel);
    } else if cx.arm() {
        // the stand-in image of the tests has a data disk and the network tools
        cx.ex.hvm_disk = true;
        cx.ex.hvm_tc = true;
    }
    // Milestone 530 (tentative number): from the fingerprint epoch 10 the strategies random and
    // swarm draw pauses, clock jumps and one-way network faults without --new-faults
    cx.epoch = cx.image_epoch();
    if new_faults_by_default(&a, cx.epoch) {
        a.new_faults = true;
        a.new_faults_default = true;
        cx.a = a.clone();
    }
    let base = Path::new(&a.image)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let named = a.manifest.is_some()
        || a.image.starts_with("explore-ob-")
        || base.starts_with("explore-ob-");
    // Every image hydo build makes carries its manifest (M136), whatever the file is called: an
    // image copied or renamed away from its explore-ob-* name keeps its own fault space instead
    // of silently getting the built-in one (whose services the image does not have).
    // An image without a manifest gets no fault space by default: the built-in one is the stack
    // example's (kafka, mysql, redis, front), and exploring it on another system's image tests
    // nothing and ends OK (the libSQL onboarding's friction item 6). Only the scripted engine of
    // the tests explores the built-in space without a manifest.
    let carried = if named || cx.env.config.pool.scripted_engine.is_some() {
        None
    } else {
        let got = if cx.arm() {
            hydo_engine::image::embedded_manifest(&cx.hvm_image()).map(|t| {
                (
                    t,
                    hydo_engine::image::embedded_file(&cx.hvm_image(), "etc/hydo/compose.json")
                        .ok(),
                )
            })
        } else {
            let img = cx.build.join(&a.image);
            hydo_engine::image::debugfs_cat(&img, "etc/hydo/hydo.yaml")
                .map(|t| (t, hydo_engine::image::embedded_compose(&img)))
        };
        match got {
            Ok(x) => Some(x),
            Err(e) => die(&no_manifest(&a.image, &e.to_string())),
        }
    };
    if named || carried.is_some() {
        // the image's parameter values: a manifest whose guest: names a parameter is read as it
        // was built (Milestone 303)
        let built_params = {
            let img = if cx.arm() {
                cx.hvm_image()
            } else {
                cx.build.join(&a.image)
            };
            hydo_engine::image::embedded_file(&img, "etc/hydo/params")
                .map(|t| hydo_manifest::parse_params_file(&t))
                .unwrap_or_default()
        };
        let sp = if let Some(m) = &a.manifest {
            Space::from_path(Path::new(m))
        } else if let Some((text, comp)) = carried {
            Space::from_text_params(
                &text,
                comp.and_then(|t| serde_json::from_str(&t).ok()),
                &built_params,
            )
        } else if cx.arm() {
            let img = cx.hvm_image();
            let text = hydo_engine::image::embedded_manifest(&img)
                .unwrap_or_else(|_| die(&format!("no etc/hydo/hydo.yaml in {}", cx.image)));
            let comp = hydo_engine::image::embedded_file(&img, "etc/hydo/compose.json")
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok());
            Space::from_text_params(&text, comp, &built_params)
        } else {
            let img = cx.build.join(&a.image);
            let text =
                hydo_engine::image::debugfs_cat(&img, "etc/hydo/hydo.yaml").unwrap_or_else(|_| {
                    die(&format!(
                        "manifest_space: no /etc/hydo/hydo.yaml in {} (not a hydo-build image?)",
                        img.display()
                    ))
                });
            let comp = hydo_engine::image::embedded_compose(&img)
                .and_then(|t| serde_json::from_str(&t).ok());
            Space::from_text_params(&text, comp, &built_params)
        };
        let sp = sp.unwrap_or_else(|e| die(&e));
        let img = if cx.arm() {
            cx.hvm_image()
        } else {
            cx.build.join(&a.image)
        };
        // Milestone 238: the version names as the image was built (its parameter values)
        let mut sp = if a.manifest.is_none() {
            let params = hydo_engine::image::embedded_file(&img, "etc/hydo/params")
                .map(|t| hydo_manifest::parse_params_file(&t))
                .unwrap_or_default();
            sp.with_params(&params)
        } else {
            sp
        };
        // Milestone 400: the kinds `--without` leaves out, refused when faults: has none of them
        if let Err(lines) = sp.leave_out(&a.without) {
            die(&lines.join("\n"));
        }
        if cx.env.config.pool.scripted_engine.is_none() {
            agent_space(&img, a.schedule.as_deref());
        }
        // one plain line; the whole fault space as JSON in the exploration's folder (Milestone
        // 247: before, this line was the JSON)
        let file = cx.out.join(FAULT_SPACE);
        let _ = std::fs::create_dir_all(&cx.out);
        let saved = std::fs::write(&file, dumps_line(&sp.describe()) + "\n").is_ok();
        eprintln!(
            "{}{}",
            sp.plain_with(&drawn(&a)),
            if saved {
                format!(" The whole fault space: {}", file.display())
            } else {
                String::new()
            }
        );
        // Milestone 521: kinds of faults: that this exploration does not draw
        if a.sweep.is_none() {
            if let Some(w) = sp.listed_not_drawn(&drawn(&a)) {
                eprintln!("hydo: warning: {w}");
            }
        }
        sp.apply(&mut cx.ex);
    }
    if !a.without.is_empty() && cx.ex.space.is_none() {
        die("hydo explore: --without: the exploration has no project's fault space (no manifest), so there is no faults: list to leave a kind out of");
    }
    let m = cx.ex.space.as_ref().map(|s| s.m.clone());
    let guest = m
        .as_ref()
        .and_then(|m| m.get("guest"))
        .filter(|g| hydo_manifest::py::truthy(g));
    // pick_ram_mib
    let (src, v) = match a.ram_mib {
        Some(r) => ("--ram-mib", json!(r)),
        None => match &m {
            Some(_) => (
                "guest.ram_mib",
                guest
                    .and_then(|g| g.get("ram_mib"))
                    .cloned()
                    .unwrap_or(json!(1024)),
            ),
            None => ("default", json!(1024)),
        },
    };
    let (lo, hi) = (256, hydo_manifest::RAM_MIB_MAX as i64);
    match v.as_i64() {
        Some(r) if (lo..=hi).contains(&r) && !v.is_boolean() => cx.ram_mib = r,
        _ => die(&format!(
            "hydo explore: {src}={}: guest RAM must be a whole number of MiB in [{lo}, {hi}] on --backend {}",
            hydo_manifest::py::repr(&v),
            a.backend
        )),
    }
    // pick_cpu
    let cpu = match &a.cpu {
        Some(c) => json!(c),
        None => guest
            .and_then(|g| g.get("cpu"))
            .cloned()
            .unwrap_or(json!("v2")),
    };
    match cpu.as_str() {
        Some(c @ ("v2" | "v3")) => cx.cpu = c.to_string(),
        _ => die(&format!(
            "hydo explore: guest CPU {}: expected v2 or v3",
            hydo_manifest::py::repr(&cpu)
        )),
    }
    // Milestone 519 (tentative number): a manifest's `guest.cpu: v3` names x86_64's AVX, which
    // the arm64 build of the same hydo.yaml leaves out; only `--cpu v3` is refused on the Mac
    if cx.cpu == "v3" && cx.ex.backend != Backend::Hvx && !cx.kvm && a.cpu.is_none() {
        cx.cpu = "v2".into();
    }
    if cx.cpu == "v3" && cx.ex.backend != Backend::Hvx && !cx.kvm {
        die(&format!(
            "hydo explore: guest CPU v3 (AVX) is an x86_64 option; --backend {} cannot run it",
            a.backend
        ));
    }
    if cx.cpu != "v2" {
        eprintln!("guest CPU: {}", cx.cpu);
    }
    // M203: the CPUID cache leaves (an x86_64 key: the Mac engine's arm64 guests have no CPUID)
    // (M204: an absent key means what it meant at the epoch the image was built at)
    // the Mac engine: the epoch decides whether its guest kernel has cgroups (M234); it was read
    // before the fault space's line (Milestone 530, tentative number)
    if cx.ex.backend == Backend::Hvx || cx.kvm {
        let (_, d) = hydo_engine::image::image_defaults(&cx.build.join(&cx.image));
        cx.cpu_cache = match guest.and_then(|g| g.get("cpu_cache")) {
            Some(v) => v.as_bool() == Some(true),
            None => d.cpu_cache,
        };
    }
    if cx.cpu_cache {
        eprintln!("guest CPU: the cache leaves of CPUID (guest.cpu_cache)");
    }
    if cx.ram_mib != 1024 {
        eprintln!("guest RAM: {} MiB", cx.ram_mib);
    }
    cx.vcpus = a.vcpus;
    if !(1..=8).contains(&a.vcpus) {
        die("hydo explore: --vcpus must be 1..8 (hvx's HVX_MAX_VCPUS)");
    }
    if a.vcpus > 1 && cx.ex.backend == Backend::Hvm && !cx.kvm {
        die("hydo explore: --vcpus > 1 needs --backend hvx or kvm (the Mac VMM has one vCPU)");
    }
    if a.vcpus > 1 && cx.kvm {
        // docs/design/kvm-vcpus.md: the KVM engine's turns are q= counted exits (qs= seeds
        // them); the bursts qb= and the stop margin are the module's
        if a.bursts || a.turn_margin.is_some() {
            die("hydo explore: --bursts and --turn-margin are hvx's; on KVM --turns draws q= and qs= (turns of VM exits)");
        }
        cx.ex.turns_in_exits = true;
    }
    if a.turns && a.vcpus < 2 {
        die(
            "hydo explore: --turns needs --vcpus N > 1 (turn tokens on a one-vCPU VM are an ERROR)",
        );
    }
    if a.sweep.as_deref() == Some("turns") {
        if a.vcpus < 2 {
            die("hydo explore: --sweep turns needs --vcpus N > 1 (the turn length q= exists only with several vCPUs)");
        }
        if let Err(e) = crate::turns::parse_range(&crate::turns::range_of(&a, cx.kvm)) {
            die(&format!("hydo explore: {e}"));
        }
    }
    cx.ex.turns = a.turns;
    cx.ex.bursts = a.bursts;
    if a.bursts && !a.turns {
        die("hydo explore: --bursts needs --turns (and --vcpus N > 1)");
    }
    if let Some(n) = a.run_limit {
        if n < 1 {
            die("hydo explore: --run-limit is a whole number of seconds, 1 or more");
        }
    }
    if let Some(tm) = a.turn_margin {
        if a.vcpus < 2 || !(8..=(1 << 20)).contains(&tm) {
            die("hydo explore: --turn-margin needs --vcpus N > 1 and a value in [8, 2^20]");
        }
    }
    cx.ex.new_faults = a.new_faults;
    cx.ex.compose = !a.no_compose;
    cx.ex.knob_rule_any = a.knob_rule == "any";
    cx.ex.concurrency = a.concurrency;
    // Q= and B= name a knob and BUGGIFY: an image without them would refuse every run
    // (hydo_control::names), so the options are refused here, once
    if let Some(m) = m.as_ref() {
        let has_knob = |t: &str| {
            m.get("knobs").and_then(Value::as_array).is_some_and(|ks| {
                ks.iter()
                    .any(|k| k.get("token").and_then(Value::as_str) == Some(t))
            })
        };
        if a.concurrency && !has_knob("Q") {
            die("hydo explore: --concurrency draws Q=, and this image's manifest has no knob Q to take it (the workload's own commands decide how many requests run at once)");
        }
        if a.buggify && !m.get("buggify").is_some_and(hydo_manifest::py::truthy) {
            die("hydo explore: --buggify draws B=, and this image's manifest does not say buggify: true");
        }
    }
    cx.ex.more_faults = a.more_faults;
    cx.ex.storage_faults = a.storage_faults;
    // Milestone 245: a drawn G= on several services at once
    if a.corrupt_several && !a.storage_faults {
        die(
            "hydo explore: --corrupt-several changes the G= that --storage-faults draws; give both",
        );
    }
    cx.ex.corrupt_several = a.corrupt_several;
    // Milestone 313: the block faults are the Mac and KVM engines' virtio disk
    if a.block_faults && cx.ex.backend == Backend::Hvx {
        die("hydo explore: --block-faults draws torn=, mis=, hang= and G=...:bad|rot, which run on the Mac and KVM engines; hvx's disk is in its kernel module, which does not have them (use --backend kvm, or the Mac)");
    }
    cx.ex.block_faults = a.block_faults;
    // M195: kills, pauses and partitions of the manifest's groups
    let has_groups = m
        .as_ref()
        .and_then(|m| m.get("groups"))
        .and_then(Value::as_array)
        .is_some_and(|g| !g.is_empty());
    if a.cluster_faults && !has_groups {
        die("hydo explore: --cluster-faults draws faults of the manifest's groups:, and this image's manifest has none (declare the cluster's nodes as a group: groups: [{name:, services: [...]}])");
    }
    cx.ex.cluster_faults = a.cluster_faults;
    // Milestone 216: pauses of the workload's own process tree
    if !(1..=3_600_000).contains(&a.pause_max) {
        die("hydo explore: --pause-max is 1 to 3600000 ms of guest time");
    }
    cx.ex.workload_pauses = a.workload_pauses;
    // Milestone 238: upgrades of the services with versions:
    let has_versions = m
        .as_ref()
        .and_then(|m| m.get("services"))
        .and_then(Value::as_array)
        .is_some_and(|s| s.iter().any(|x| x.get("versions").is_some()));
    if a.upgrades && !has_versions {
        die("hydo explore: --upgrades switches services to their other versions, and no service of this image's manifest has versions: (MANIFEST.md, \"Versions of a service and upgrades\")");
    }
    cx.ex.upgrades = a.upgrades;
    // Milestone 375: steps and drifts of one service's own clock
    let has_own_clock = m
        .as_ref()
        .and_then(|m| m.get("services"))
        .and_then(Value::as_array)
        .is_some_and(|s| {
            s.iter()
                .any(|x| x.get("clock").and_then(Value::as_str) == Some("own"))
        });
    if a.service_clocks && !has_own_clock {
        die("hydo explore: --service-clocks steps one service's own clock, and no service of this image's manifest has clock: own (MANIFEST.md, \"One service's own clock\")");
    }
    cx.ex.service_clocks = a.service_clocks;
    // Milestone 393: answers in another order and requests sent twice, and link cuts
    cx.ex.answer_faults = a.answer_faults;
    if a.answer_faults && cx.ex.pf_targets.is_empty() {
        die("hydo explore: --answer-faults acts on the routes of fakes and HTTP proxies, and this image's manifest has none (or its faults: does not allow protocol)");
    }
    cx.ex.link_cuts = a.link_cuts;
    cx.ex.setup_faults = a.setup_faults;
    cx.ex.pause_max = a.pause_max;
    // Milestone 226: the earliest start and the lengths of a drawn pause
    if a.pause_min < 0 || a.pause_min > a.pause_max {
        die("hydo explore: --pause-min is 0 to --pause-max ms of guest time");
    }
    cx.ex.pause_min = a.pause_min;
    if let Some(list) = &a.pause_lengths {
        let mut v = Vec::new();
        for x in list.split(',') {
            match x.parse::<i64>() {
                Ok(n) if (1..=3_600_000).contains(&n) && !x.starts_with('0') => v.push(n),
                _ => die(&format!(
                    "hydo explore: --pause-lengths {x:?}: each length is 1 to 3600000 ms of \
                     guest time, written without leading zeros, several with commas"
                )),
            }
        }
        cx.ex.pause_lengths = v;
    }
    // Milestone 226: pauses of threads of the workload
    // (Milestone 234: the Mac and KVM engines' guest kernels have cgroups for images built at
    // the fingerprint epoch 3 and later)
    if a.pause_threads.is_some()
        && cx.ex.backend != Backend::Hvx
        && !hydo_image::defaults(cx.epoch, "").cgroups
    {
        die(&format!("hydo explore: --pause-thread needs the guest kernel's cgroup v2 freezer, and this image was built at fingerprint epoch {}, whose guest kernels of the Mac and KVM engines have no cgroups; rebuild the image with this hydo (hydo build), use --pause-workload, or explore on hvx", cx.epoch));
    }
    if let Some(list) = &a.pause_threads {
        let mut targets: Vec<String> = Vec::new();
        if a.workload_pauses {
            targets.push(crate::space::WORKLOAD.to_string());
        }
        for n in list.split(',') {
            let t = format!("{}/{n}", crate::space::WORKLOAD);
            let probe = format!("disk=none | run P={t}@0~0:10");
            if let Err(e) = hydo_schedule::Schedule::parse(&probe) {
                die(&format!(
                    "hydo explore: --pause-thread {n:?}: {} (a thread name as \
                     /proc/<pid>/task/<tid>/comm shows it, optionally #<k> for the k-th thread \
                     of that name; several names with commas)",
                    e.message
                ));
            }
            if !targets.contains(&t) {
                targets.push(t);
            }
        }
        cx.ex.workload_pauses = true;
        cx.ex.pause_targets = targets;
    }
    // M139: reactions (A=) from their own stream
    if let Some(r) = &a.reactive {
        cx.ex.react_fault = r == "fault" || r == "both";
        cx.ex.react_heal = r == "heal" || r == "both";
    }
    // Milestone 305: the fault reactions' kills at the event's moment
    if a.kill_now && !cx.ex.react_fault {
        die("hydo explore: --kill-now changes the kills of the fault reactions; give --reactive fault or both");
    }
    cx.ex.react_kill_now = a.kill_now;
    let ids = |v: &str| -> Vec<String> {
        v.split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect()
    };
    if let Some(v) = &a.react_events {
        cx.ex.react_events = ids(v);
    } else if m.is_some() && cx.ex.react_fault {
        die("hydo explore: --reactive fault|both on a manifest needs --react-events (the assertion ids of the system's SDK records to react to; the defaults are the stack's)");
    }
    if let Some(v) = &a.heal_events {
        cx.ex.heal_events = ids(v);
    } else if m.is_some() && cx.ex.react_heal {
        die("hydo explore: --reactive heal|both on a manifest needs --heal-events (the assertion ids that mean a client request made no progress; the defaults are the stack's)");
    }
    aim_setup(&mut cx);
    cx.ex.freeze_call = a.freeze_call;
    cx.ex.fc_nmax = a.fc_nmax;
    cx.ex.protocol_faults = a.protocol_faults;
    if a.protocol_faults && cx.ex.pf_targets.is_empty() {
        die("hydo explore: --protocol-faults needs an image whose manifest has fakes: or proxies: (and allows `protocol` in faults:, or has no faults: list)");
    }
    if a.protocol_cover && cx.ex.pf_targets.is_empty() {
        die("hydo explore: --protocol-cover needs an image whose manifest has fakes: or proxies: (and allows `protocol` in faults:, or has no faults: list)");
    }
    if a.protocol_cover && a.sweep.is_some() {
        die("hydo explore: --protocol-cover goes with a seeded exploration (--seeds); --sweep protocol tries every rule kind on every target in every step without it");
    }
    cx.ex.grpc_on = a.grpc_faults;
    cx.ex.grpc_targets = if a.grpc_faults {
        grpc_targets(m.as_ref())
    } else {
        Vec::new()
    };
    if a.grpc_faults && cx.ex.grpc_targets.is_empty() {
        die("hydo explore: --grpc-faults needs an image whose manifest has a proxy with protocol: grpc (and allows `protocol` in faults:, or has no faults: list)");
    }
    if a.freeze_call && cx.ex.fc_pairs.is_empty() {
        die("hydo explore: --freeze-call needs an image whose manifest lists `freeze` in faults: and has two services that talk");
    }
    if a.more_faults && cx.ex.backend == Backend::Hvm {
        die(&format!(
            "hydo explore: --more-faults draws cf= (a power cut at the k-th disk FLUSH), which only \
             the hvx engine applies (x86_64 Linux with hydo's kernel module); --backend {} cannot \
             (hydo guide capabilities); explore without it, for example --strategy process",
            if cx.kvm { "kvm" } else { "hvm" }
        ));
    }
    if a.more_faults && a.cf_range != "auto" {
        let r: Vec<i64> = a
            .cf_range
            .split('-')
            .filter_map(|v| v.trim().parse().ok())
            .collect();
        if r.len() != 2 {
            die(&format!(
                "hydo explore: --cf-range {}: lo-hi or auto",
                a.cf_range
            ));
        }
        cx.ex.cf_range = Some((r[0], r[1]));
    }
    cx.ex.preempt = a.preempt;
    cx.ex.pct_exits = a
        .pct_exits
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    cx.ex.buggify = a.buggify;
    cx.ex.no_faults = a.no_faults;
    cx.ex.timing = a.timing;
    cx.ex.tj_pm = a
        .tj_pm
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    cx.steer = steer_source(&a, m.as_ref()).unwrap_or_else(|e| die(&e));
    // Milestone 461 (tentative number): a test program whose seeds would draw nothing
    if test_default_applies(&a, cx.ex.space.as_ref()) {
        let kind = crate::refuse::kind_of(&cx.ex, cx.kvm);
        let mut with = cx.ex.clone();
        with.timing = true;
        with.preempt = true;
        if crate::refuse::refusals(&with, &a.strategy, kind, cx.vcpus as u32, cx.epoch).is_empty() {
            cx.ex.timing = true;
            cx.ex.preempt = true;
            eprintln!("{TEST_DEFAULT_NOTE}");
        }
    }
    // Milestone 565 (tentative number): the seeds of races among the seeds of `random`, when
    // the image can run them (a port to slot, tc); without, every seed draws faults as before
    let every = races_every_of(&a, cx.epoch);
    if every > 0 && a.sweep.is_none() && a.schedule.is_none() && !a.no_faults {
        match cx.ex.races_refusal() {
            None => {
                cx.ex.races_every = every;
                eprintln!("{}", races_note(every, a.races_every.is_none()));
            }
            Some(why) if a.races_every.is_some() => {
                eprintln!("hydo explore: --races-every: no seed looks for races: {why}")
            }
            Some(_) => {}
        }
    }
    // Milestone 345: the options the engine or the image cannot use, all at once
    let kind = crate::refuse::kind_of(&cx.ex, cx.kvm);
    let mut lines = crate::refuse::refusals(&cx.ex, &a.strategy, kind, cx.vcpus as u32, cx.epoch);
    // Milestone 348: an option whose draws the explorer's own rendering drops entirely; a sweep
    // and a given schedule draw no seed's faults
    if a.sweep.is_none() && a.schedule.is_none() {
        let (mut refused, mut warned) = crate::refuse::nothing_drawn(&cx.ex, &a.strategy);
        // Milestone 530 (tentative number): the epoch's default is no option the user gave
        if a.new_faults_default {
            let given = |l: &String| !l.contains(" --new-faults ");
            refused.retain(given);
            warned.retain(given);
        }
        for w in warned {
            eprintln!("{w}");
        }
        for r in refused {
            let name = r.split(' ').nth(2).unwrap_or_default();
            if !lines.iter().any(|l| l.split(' ').nth(2) == Some(name)) {
                lines.push(r);
            }
        }
    }
    if !lines.is_empty() {
        die(&lines.join("\n"));
    }
    cx
}

/// Milestone 530 (tentative number): whether the strategy draws pauses, clock jumps and one-way
/// network faults without `--new-faults`: `random` and `swarm` do for an image built at the
/// fingerprint epoch 10 or later ([`hydo_image::EpochDefaults::explore_new_faults`]), unless
/// `--no-new-faults` is given. Before, campaign T explored ten apps whose `faults:` lists those
/// kinds and drew none of them (Milestone 521). An image of an older epoch keeps the draw of every
/// seed. `process` and `swarm-pos` draw those kinds themselves.
pub fn new_faults_by_default(a: &Args, epoch: u64) -> bool {
    !a.new_faults
        && !a.no_new_faults
        && matches!(a.strategy.as_str(), "random" | "swarm")
        && hydo_image::defaults(epoch, "").explore_new_faults
}

/// Milestone 565 (tentative number): every how many seeds of the strategy `random` look for
/// races: `--races-every N`, else [`hydo_image::EXPLORE_RACES_EVERY`] for an image built at the
/// fingerprint epoch 12 or later ([`hydo_image::EpochDefaults::explore_races`]), else 0 (none).
/// The other strategies draw as before.
pub fn races_every_of(a: &Args, epoch: u64) -> u64 {
    if a.strategy != "random" {
        return 0;
    }
    match a.races_every {
        Some(n) => n.max(0) as u64,
        None if hydo_image::defaults(epoch, "").explore_races => hydo_image::EXPLORE_RACES_EVERY,
        None => 0,
    }
}

/// Milestone 565 (tentative number): the line that names the seeds of races.
pub fn races_note(every: u64, by_default: bool) -> String {
    let which = if every == 1 {
        "every seed".to_string()
    } else {
        format!(
            "every {} seed ({}, {}, {}, ...)",
            ordinal(every),
            every,
            2 * every,
            3 * every
        )
    };
    format!(
        "hydo explore: {which} draws no fault: it makes concurrent requests meet, with lockstep \
         slots on the services' ports and several commands in every round, to find races \
         between requests (hydo guide races).{}",
        if by_default {
            " It does so by default from the fingerprint epoch 12 on; --races-every 0 leaves them \
             out."
        } else {
            ""
        }
    )
}

fn ordinal(n: u64) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Milestone 461 (tentative number): the line of [`test_default_applies`]'s default.
pub const TEST_DEFAULT_NOTE: &str = "hydo explore: a test program (workload.kind: test) on one \
     vCPU, and no option that varies its timing: drawing --preempt --timing, which move the \
     guest's timer ticks and add ticks that preempt its threads (hydo guide flaky-tests). Give the \
     test's runtime more threads than vCPUs (TOKIO_WORKER_THREADS=2, GOMAXPROCS=2) so that a \
     tick can switch between them";

/// Milestone 461 (tentative number): whether an exploration of a test program gets `--preempt
/// --timing` by default. Without an option that varies the timing, the seeds of a test program
/// without `faults:` all draw the same schedule, so every run of `hydo explore` was the same run.
/// In bug campaign Q, one vCPU, two tokio worker threads and `--preempt --timing` made DataFusion's
/// flaky doctest fail in 21 of 60 schedules, where turn sweeps on 2 and 4 vCPUs failed in none
/// of 93. The default applies to a seeded exploration on one vCPU of an image whose manifest has
/// `workload.kind: test` and no fault kinds, when none of `--timing`, `--preempt`, `--turns`,
/// `--pause-workload`, `--pause-thread`, `--reactive` and `--reactive-at` is given.
pub fn test_default_applies(a: &crate::args::Args, sp: Option<&Space>) -> bool {
    sp.is_some_and(|sp| sp.test && sp.faults.is_empty())
        && a.vcpus == 1
        && a.sweep.is_none()
        && a.schedule.is_none()
        && !a.timing
        && !a.preempt
        && !a.turns
        && !a.workload_pauses
        && a.pause_threads.is_none()
        && a.reactive.is_none()
        && a.reactive_at.is_none()
}

/// `--reactive-at` (Milestone 345, [`crate::aim`]): the grid of aimed reactions, and the seeds
/// it takes when `--seeds` is not given (the whole grid once).
fn aim_setup(cx: &mut Cx) {
    let a = cx.a.clone();
    let Some(ev) = &a.reactive_at else {
        if a.react_delays.is_some() || a.react_actions.is_some() {
            die("hydo explore: --react-delays and --react-actions set the grid of --reactive-at; give --reactive-at EVENT too");
        }
        return;
    };
    if a.reactive.is_some() || a.kill_now {
        die("hydo explore: --reactive-at tries every reaction of its grid in turn, and --reactive and --kill-now draw reactions at random; give one of them (the actions of --reactive-at come from --react-actions, kill-now among them)");
    }
    if a.sweep.is_some() || a.steer.is_some() || a.steer_match.is_some() || a.search.is_some() {
        die("hydo explore: --reactive-at goes with a seeded exploration (--seeds), not with --sweep, --steer, --steer-match or --search");
    }
    let fail = |e: String| -> ! { die(&format!("hydo explore: {e}")) };
    let events = crate::aim::parse_events(ev).unwrap_or_else(|e| fail(e));
    let delays = crate::aim::parse_delays(
        a.react_delays
            .as_deref()
            .unwrap_or(crate::aim::DELAYS_DEFAULT),
    )
    .unwrap_or_else(|e| fail(e));
    // an action the manifest's faults or the engine leave out of a schedule is no action
    let ex = cx.ex.clone();
    let keep = |act: &str| {
        let mut s = S::new(if act == "cut" { "cut" } else { "none" }, 0);
        s.a.push(crate::sched::Ra {
            event: "x".into(),
            nth: 1,
            at: 0,
            delay: 0,
            action: act.to_string(),
        });
        ex.render(&s).contains(&format!("A=x:{act}"))
    };
    let storage: Vec<String> = cx
        .ex
        .space
        .as_ref()
        .map(|sp| sp.storage_svcs.clone())
        .unwrap_or_default();
    let actions = crate::aim::actions(
        a.react_actions.as_deref(),
        &cx.ex.pause_svcs,
        &storage,
        &keep,
    )
    .unwrap_or_else(|e| fail(e));
    let aim = crate::aim::Aim {
        events,
        delays,
        actions,
    };
    if aim.cells() > crate::aim::CELLS_MAX {
        fail(format!(
            "--reactive-at: {} schedules in the grid, more than {}; give fewer events, delays or actions",
            aim.cells(),
            crate::aim::CELLS_MAX
        ));
    }
    if !a.seeds_given && a.schedule.is_none() {
        cx.a.seeds = format!("1-{}", aim.cells());
    }
    eprintln!("{}", aim.words());
    // Milestone 355: seeds that are not whole rounds of the grid say which cells they run
    if a.seeds_given && a.schedule.is_none() && a.shard.is_none() {
        if let Some((lo, hi)) = hydo_manifest::ci::parse_seeds(&a.seeds) {
            if let Some(w) = aim.seeds_words(lo, hi) {
                eprintln!("{w}");
            }
        }
    }
    cx.ex.aim = Some(aim);
}

/// `--steer ID` (a manifest `steer:` entry of that id, else the SDK's records of that id) or
/// `--steer-match REGEX`, with the goal of `--steer-goal`, else of the entry (M209).
fn steer_source(
    a: &Args,
    m: Option<&Value>,
) -> Result<Option<(crate::steer::Source, Option<crate::steer::Goal>)>, String> {
    use crate::steer::{Goal, Source};
    let given = a.steer_goal.as_deref().and_then(Goal::parse);
    let pattern = |re: &str, what: &str| {
        regex::Regex::new(re)
            .map_err(|e| format!("hydo explore: {what}: not a regular expression: {e}"))
    };
    let src = if let Some(re) = &a.steer_match {
        (
            Source::Pattern {
                id: "match".into(),
                re: pattern(re, "--steer-match")?,
            },
            given,
        )
    } else if let Some(id) = &a.steer {
        let entry = m
            .and_then(|m| m.get("steer"))
            .and_then(Value::as_array)
            .and_then(|v| {
                v.iter()
                    .find(|e| e.get("id").and_then(Value::as_str) == Some(id.as_str()))
            });
        match entry {
            Some(e) => {
                let re = e.get("match").and_then(Value::as_str).unwrap_or_default();
                let goal =
                    given.or_else(|| e.get("goal").and_then(Value::as_str).and_then(Goal::parse));
                (
                    Source::Pattern {
                        id: id.clone(),
                        re: pattern(re, &format!("steer: {id}: match"))?,
                    },
                    goal,
                )
            }
            None => (Source::Sdk { id: id.clone() }, given),
        }
    } else {
        return Ok(None);
    };
    if a.sweep.is_some() || a.schedule.is_some() {
        return Err("hydo explore: --steer goes with a seeded exploration (--seeds), not with --sweep or --schedule".into());
    }
    Ok(Some(src))
}

/// The refusal for an image whose manifest cannot be read (and no `--manifest`): the explorer
/// would otherwise explore the built-in fault space of hydo's stack example, whose services the
/// image does not have.
/// The options of `hydo explore` that draw fault kinds of their own ([`crate::space::Drawn`]).
fn drawn(a: &Args) -> crate::space::Drawn {
    crate::space::Drawn {
        new_faults: a.new_faults,
        new_faults_default: a.new_faults_default,
        strategy: a.strategy.clone(),
        protocol: a.protocol_faults || a.protocol_cover,
        grpc: a.grpc_faults,
        storage: a.storage_faults,
        cluster: a.cluster_faults,
        workload_pauses: a.workload_pauses && a.pause_threads.is_none(),
        thread_pauses: a.pause_threads.is_some(),
        upgrades: a.upgrades,
        block: a.block_faults,
        service_clocks: a.service_clocks,
        answer_faults: a.answer_faults,
        link_cuts: a.link_cuts,
        setup_faults: a.setup_faults,
        aimed: a.reactive_at.is_some(),
    }
}

pub fn no_manifest(image: &str, why: &str) -> String {
    format!(
        "hydo: {image}: cannot read the image's manifest (/etc/hydo/hydo.yaml: {why}), so there \
         is no fault space to explore; every image hydo build makes carries one: build the \
         image with hydo build, or name its manifest with --manifest <hydo.yaml>"
    )
}

/// The image of a manifest's space (M126): an agent image, whose manifest must be one the
/// controller drives. Every fault kind of the space is driven since the clock seam (M122: `T=`,
/// `guest.clock_after_cut`) and BUGGIFY (`B=`, `--buggify`) landed. A shell-init image is refused
/// (Milestone 145).
fn agent_space(img: &Path, schedule: Option<&str>) {
    if let Err(e) = hydo_engine::image::control(img) {
        die(&format!("hydo: {e}"));
    }
    let plan = match hydo_control::agent::plan_of_image(img) {
        Ok(p) => p,
        Err(e) => die(&format!(
            "hydo: {}: an agent image whose manifest the host controller cannot drive yet: {e}",
            img.display()
        )),
    };
    // `--schedule`: a token naming what the image does not have is refused before any VM
    // (hydo_control::names), as `hydo run` refuses it
    if let Some(Ok(s)) = schedule.map(hydo_schedule::Schedule::parse) {
        if let Err(e) = hydo_control::names::check(&plan, &s) {
            die(&format!("hydo explore: --schedule: {e}"));
        }
        for w in hydo_control::names::step_warnings(&plan, &s) {
            eprintln!("hydo explore: warning: --schedule: {w}");
        }
    }
    eprintln!(
        "agent image: the host controller drives {} (/etc/hydo/control)",
        img.display()
    );
}

/// Build the engine and size the pool. The snapshot store: in memory when every worker's VM and
/// its in-memory S0/S1 fit in the available memory (hvx; the pool line says which; until M144
/// `HYDO_SNAPSHOTS=files|memory` decided, for the deleted C engine).
fn make_pool(cx: &Cx) -> Pool {
    let consoles = cx.out.join("consoles");
    let mut extra = Vec::new();
    if let Some(tm) = cx.a.turn_margin {
        extra.push(format!("{}={tm}", hydo_config::registry::HVX_TURN_MARGIN));
    }
    // Milestone 461 (tentative number): `--run-limit SECS`, the host time for each phase (on
    // every engine since Milestone 462)
    let limit = |kind| {
        cx.a.run_limit
            .map(|n| hydo_engine::run_limit_env(kind, n as u64))
    };
    if let Some((k, v)) = limit(hydo_engine::EngineKind::Hvx) {
        extra.push(format!("{k}={v}"));
    }
    let mut want_dev = None;
    // Milestone 516 (tentative number): how an hvx pool makes its VMs ahead, decided before its
    // engines get their words
    let plan =
        (cx.ex.backend == Backend::Hvx && !cx.kvm && cx.env.config.pool.scripted_engine.is_none())
            .then(|| {
                let image = cx.build.join(&cx.image);
                let img = std::fs::metadata(&image)
                    .map(|m| m.len() >> 20)
                    .unwrap_or(0);
                let data = data_partition_mib(&image).unwrap_or(img);
                hvx_plan(
                    free_threads(),
                    hydo_engine::available_mib(),
                    cx.ram_mib as u64,
                    img,
                    data,
                    cx.a.workers,
                    hvx_reuses(&cx.env.config.env, cx.vcpus),
                )
            });
    if plan.is_some_and(|p| p.one_ahead) {
        extra.push(hvx_ahead_word(&cx.out));
    }
    // Milestone 525 (tentative number): `sudo` resets the environment, so a configured
    // HYDO_HVX_REUSE=0 reaches the engine program only as a word
    if plan.is_some_and(|p| !p.reuse) && !cx.env.config.env.not_0(HYDO_HVX_REUSE) {
        extra.push(format!("{HYDO_HVX_REUSE}=0"));
    }
    let (engine, spec): (Arc<dyn ControlledEngine + Send + Sync>, BootSpec) = if cx.kvm {
        let mut e = hydo_engine::kvm::Kvm::for_release(&cx.env.root, cx.env.config.env.clone());
        e.env.extend(limit(hydo_engine::EngineKind::Kvm));
        let image = cx.build.join(&cx.image);
        let mut spec = BootSpec {
            image,
            ram_mib: cx.ram_mib as u32,
            vcpus: cx.vcpus as u32,
            cpu: if cx.cpu == "v3" {
                CpuLevel::V3
            } else {
                CpuLevel::V2
            },
            cpu_cache: cx.cpu_cache,
            epoch: cx.epoch,
            kernel: PathBuf::new(),
            initrd: None,
            outdir: consoles,
            snapshots: SnapshotStore::Memory,
        };
        if cx.env.config.pool.scripted_engine.is_none() {
            // the KVM build of the image's recorded kernel, and its initramfs (hydo-kvm)
            let dirs = [
                cx.build.clone(),
                cx.env.root.join("hv").join("kvm").join("linux").join("out"),
            ];
            let b = hydo_engine::kvm::boot_files_n(
                &spec.image,
                &dirs,
                cx.env.config.kvm.kernel.as_deref(),
                spec.vcpus,
            )
            .unwrap_or_else(|e| die(&format!("hydo: {e}")));
            if let Some(n) = &b.note {
                eprintln!("hydo: {n}");
            }
            spec.kernel = b.kernel;
            spec.initrd = Some(b.initrd);
        }
        (Arc::new(e), spec)
    } else if cx.ex.backend == Backend::Hvm {
        let e = hvm::Hvm {
            hvmx: hvm::program(&cx.env.root, &cx.env.config.hvm),
            env: limit(hydo_engine::EngineKind::Hvm).into_iter().collect(),
            config: cx.env.config.env.clone(),
        };
        let spec = BootSpec {
            image: cx.hvm_image(),
            ram_mib: cx.ram_mib as u32,
            vcpus: 1,
            cpu: CpuLevel::V2,
            cpu_cache: false,
            epoch: cx.epoch,
            kernel: cx
                .hvm_kernel
                .clone()
                .unwrap_or_else(|| cx.hvm_default_kernel()),
            initrd: None,
            outdir: consoles,
            snapshots: SnapshotStore::Files,
        };
        (Arc::new(e), spec)
    } else {
        let e = hvx::Hvx {
            engine: hvx::program(&cx.env.root, &cx.env.config.engine),
            hvx_run: Some(cx.env.config.paths.hvx_run.clone()),
            extra_env: extra,
            env: hvx::wrapper_env(&cx.env.config.engine),
            config: cx.env.config.env.clone(),
        };
        // Milestone 502 (tentative number): every worker's engine must open this device
        want_dev = Some(e.device());
        let spec = BootSpec {
            image: cx.build.join(&cx.image),
            ram_mib: cx.ram_mib as u32,
            vcpus: cx.vcpus as u32,
            cpu: if cx.cpu == "v3" {
                CpuLevel::V3
            } else {
                CpuLevel::V2
            },
            cpu_cache: cx.cpu_cache,
            epoch: cx.epoch,
            kernel: cx.build.join("bzImage"),
            initrd: Some(cx.build.join("initramfs-kafka.cpio.gz")),
            outdir: consoles,
            snapshots: SnapshotStore::Files,
        };
        // the kernel and initramfs the image's record names (M155)
        let mut spec = spec;
        if cx.env.config.pool.scripted_engine.is_none() {
            let b = hydo_engine::image::boot_files(
                &spec.image,
                &spec.kernel,
                spec.initrd.as_deref(),
                None,
                &[],
            )
            .unwrap_or_else(|e| die(&format!("hydo: {e}")));
            if let Some(n) = &b.note {
                eprintln!("hydo: {n}");
            }
            spec.kernel = b.kernel;
            spec.initrd = b.initrd;
        }
        (Arc::new(e), spec)
    };
    // Every image is an agent image driven by the host controller, also one explored without a
    // manifest space (the stack's schedules, as hydo-bench draws them, M129); one it cannot drive
    // (a shell-init image, or one without an embedded manifest) is refused with the controller's
    // message instead of every worker failing to start.
    let engine: Arc<dyn Engine + Send + Sync> = if let Some(p) = &cx.env.config.pool.scripted_engine
    {
        // the explorer's own tests (crate::scripted)
        Arc::new(crate::scripted::ScriptedEngine {
            program: p.clone(),
            kind: engine.kind(),
        })
    } else {
        match hydo_control::agent::AgentEngine::for_image(engine, &spec.image) {
            Ok(a) => {
                let a = a.with_control(&cx.env.config.control);
                // Milestone 511 (tentative number): runs without their resource account say so
                if let Some(w) = a.account_off(&spec.kernel) {
                    eprintln!("hydo explore: {w}");
                }
                // Milestone 432 (tentative number): the eventually checks of known findings stop
                // waiting a minute after their anchor
                let keys: Vec<String> = cx
                    .known_findings
                    .as_ref()
                    .map(|k| k.accepted.iter().map(|x| x.key.clone()).collect())
                    .unwrap_or_default();
                let (a, ids) = a.with_known(&keys);
                if !ids.is_empty() {
                    eprintln!(
                        "hydo explore: the checks {} are known findings (--known-findings): each stops waiting at a failing try {} s after its anchor, not at its deadline",
                        ids.join(", "),
                        hydo_control::plan::KNOWN_WAIT_S
                    );
                }
                Arc::new(a)
            }
            Err(e) => die(&format!("hydo: {e}")),
        }
    };
    let (n, spec, boots, mem) = size_pool(cx, engine.as_ref(), spec, plan);
    let host = Host {
        outdir: cx.out.clone(),
        onboard: cx.env.root.join("hydo").join("onboard"),
        known: cx.known.clone(),
        pool: cx.env.config.pool.clone(),
        contracts: match hydo_contracts::plan::plan_of_image(&spec.image) {
            Some(Ok(p)) => Some(Arc::new(p)),
            Some(Err(e)) => die(&format!("hydo: {e}")),
            None => None,
        },
        boots: crate::pool::BootGate::new(boots),
        device: want_dev,
        mem,
    };
    let (cache_image, cache_engine) = if cx.env.config.pool.cache.is_some() {
        cache_identity(cx)
    } else {
        (cx.image.clone(), cx.engine_args().join(" "))
    };
    let kind = engine.kind();
    let pool = Pool::new(engine, spec, n, host, cache_image, cache_engine);
    // Milestone 339: a schedule this exploration already ran takes the earlier result
    pool.answer_repeats(!cx.a.rerun_repeats);
    // Milestone 340: shrink candidates continue from snapshots of earlier runs
    let on =
        cx.a.shrink_snapshots
            .or(cx.env.config.pool.shrink_snapshots)
            .unwrap_or_else(|| shrink_snapshots_default(kind));
    let (keep, per_run) = cx
        .env
        .config
        .pool
        .shrink_snapshots_keep
        .unwrap_or_else(|| shrink_snapshots_keep(cx.ram_mib as u64));
    pool.shrink_from_snapshots(on, cx.a.check_continued, keep, per_run);
    pool
}

/// The tag of the run of `--first-run` in the pool (Milestone 453, tentative number).
pub const FIRST_RUN_TAG: &str = "first-run";

/// Milestone 453 (tentative number): `--first-run S --first-out DIR` runs the schedule S on the
/// first worker that has booted, before any schedule of the exploration, and moves its files
/// into DIR under the names of `hydo run`'s ([`hydo_control::agent::move_run_as_one`]). `hydo
/// onboard --auto` runs its run without faults so: the exploration's workers then boot and
/// provision the guest once for both, where `hydo run` and the exploration each did it before.
/// The run is the worker's run from S1, as every run of an exploration is, so its result is the
/// one `hydo run` gives. It is not one of the exploration's runs: no event, no statistics, no
/// failure. Whether the exploration goes on: [`Env::first_run_done`]'s answer, else whether the
/// verdict is OK.
fn first_run(cx: &Cx, pool: &Pool, sched: &str) -> bool {
    let t = Instant::now();
    let res = pool.run_all(&[(FIRST_RUN_TAG.to_string(), sched.to_string())], true);
    let r = match res.get(FIRST_RUN_TAG) {
        Some((_, r)) => r.clone(),
        None => return false,
    };
    // not one of the exploration's runs
    pool.ledger.lock().expect("lock").jobs.remove(FIRST_RUN_TAG);
    let dir = PathBuf::from(cx.a.first_out.clone().unwrap_or_default());
    // no worker booted: the pool answered every run with an empty worker error
    let none_booted = !r.contains_key("line")
        && r.get("verdict").and_then(Value::as_str) == Some("ERROR worker: ''");
    if none_booted {
        if let Some(goes_on) = failed_boot_as_first_run(cx, pool, sched, &dir) {
            return goes_on;
        }
    }
    let boot = r
        .get("worker")
        .and_then(Value::as_u64)
        .map(|w| cx.out.join(format!("worker-{w}.control.boot.jsonl")))
        .filter(|p| p.is_file());
    hydo_control::agent::move_run_as_one(
        &cx.out.join("consoles"),
        FIRST_RUN_TAG,
        boot.as_deref(),
        &dir,
    );
    let line = r
        .get("line")
        .map(crate::py::py_str)
        .unwrap_or_default()
        .replacen(&format!("RESULT {FIRST_RUN_TAG} "), "RESULT one ", 1);
    let _ = std::fs::write(
        dir.join("engine.log"),
        format!(
            "hydo explore: the run of --first-run on worker {} of {}, {:.1} s after the explorer started\n{line}\n",
            r.get("worker").and_then(Value::as_u64).unwrap_or(0),
            cx.out.display(),
            t.elapsed().as_secs_f64(),
        ),
    );
    let mut r = r;
    r.insert("line".into(), Value::String(line));
    let goes_on = match cx.env.first_run_done {
        Some(f) => f(&dir, &r),
        None => results::verdict_of(&r).kind == "ok",
    };
    if !goes_on {
        // a run that passed stops the exploration only by the caller's word (Milestone 456,
        // tentative number: `hydo onboard --auto` raises guest RAM first)
        let v = results::verdict_of(&r);
        let how = if v.kind == "ok" {
            format!("passed ({}), and its caller stops", v.text)
        } else {
            format!("ended {}; ", v.text) + "the exploration stops"
        };
        eprintln!(
            "hydo explore: the first run ({sched}) {how} before its first schedule (its files: {})",
            dir.display()
        );
    }
    goes_on
}

/// Milestone 456 (tentative number): when no worker booted, the first worker whose boot ended
/// before S1 with a RESULT line ([`hydo_control::agent::BOOT_RESULT`]) gives `--first-run`'s
/// folder: its boot transcript, console, engine diagnostics, and the services' logs and
/// commands, under the names of `hydo run`'s, and its RESULT line as the run's. The boot is the
/// boot of `hydo run` up to S1, so `hydo onboard --auto` diagnoses it without booting the guest
/// once more: before, it ran `hydo run` for the diagnosis, 340 s for the Chatwoot example on the
/// bare-metal machine. None when no worker left such a line (the caller then stops as before).
fn failed_boot_as_first_run(cx: &Cx, pool: &Pool, sched: &str, dir: &Path) -> Option<bool> {
    let (w, result) = (0..pool.workers()).find_map(|w| {
        let p = cx
            .out
            .join(format!("worker-{w}.{}", hydo_control::agent::BOOT_RESULT));
        let t = std::fs::read_to_string(p).ok()?;
        t.starts_with("RESULT boot ").then_some((w, t))
    })?;
    let line = result.trim_end().replacen("RESULT boot ", "RESULT one ", 1);
    let worker = format!("worker-{w}");
    let boot = cx.out.join(format!("{worker}.control.boot.jsonl"));
    hydo_control::agent::move_run_as_one(
        &cx.out.join("consoles"),
        &worker,
        Some(boot.as_path()).filter(|p| p.is_file()),
        dir,
    );
    let _ = std::fs::copy(
        cx.out.join("consoles").join("boot.log"),
        dir.join("one.log"),
    );
    let _ = std::fs::copy(
        cx.out.join(format!("{worker}.err")),
        dir.join("one.engine.err"),
    );
    let _ = std::fs::write(
        dir.join("engine.log"),
        format!(
            "hydo explore: the boot of worker {w} of {} did not reach S1, so --first-run's schedule did not run; its boot's files\n{line}\n",
            cx.out.display(),
        ),
    );
    let mut r = crate::pool::parse_result(&line, w);
    r.insert("line".into(), Value::String(line));
    // the caller writes the folder's result.json (and its diagnosis); a boot that did not reach
    // S1 never lets the exploration go on
    if let Some(f) = cx.env.first_run_done {
        f(dir, &r);
    }
    eprintln!(
        "hydo explore: the boot of worker {w} ended {} before the first run ({sched}); the exploration stops before its first schedule (its files: {})",
        results::verdict_of(&r).text,
        dir.display()
    );
    Some(false)
}

/// Whether shrink candidates continue from snapshots on engine `kind` when neither the options
/// nor `HYDO_SHRINK_SNAPSHOTS` say (Milestone 340, docs/design/shrink-snapshots.md): on for an
/// engine where every continued candidate of the proofs gave its run from S1's RESULT, consoles
/// and control transcripts, and the shrinks took less time. That is KVM: 164 compared runs on
/// three Intel and one AMD runner matched, a snapshot cost under 10 ms, and the shrinks took 1 %
/// to 7 % less. On the Mac engine every compared run matched too, but a snapshot of a 1 GiB
/// guest costs about 0.12 s, and the shrinks took longer; hvx refuses the snapshots of `cf=`
/// and timing schedules.
pub fn shrink_snapshots_default(kind: hydo_engine::EngineKind) -> bool {
    kind == hydo_engine::EngineKind::Kvm
}

/// How many shrink snapshots a worker keeps and one run takes for a guest of `ram_mib`
/// (Milestone 340): a Mac snapshot is a file of the guest RAM's pages that are not zero, and its
/// making reads the whole guest RAM, so a guest of 2 GiB or more keeps 4 and takes 2 per run;
/// a smaller one keeps 8 and takes 4.
pub fn shrink_snapshots_keep(ram_mib: u64) -> (usize, usize) {
    if ram_mib >= 2048 {
        (4, 2)
    } else {
        (8, 4)
    }
}

/// The line and the file `shrink-snapshots.json` of an exploration whose shrinks used snapshots
/// (Milestone 340): what continued, how much of the guest clock it skipped, and with
/// `--check-continued` what was compared and what differed.
fn report_prefix(out: &Path, st: &crate::pool::PrefixStats) {
    if st.runs == 0 {
        return;
    }
    let share = if st.clock > 0 {
        100.0 * st.skipped as f64 / st.clock as f64
    } else {
        0.0
    };
    let mut line = format!(
        "hydo explore: shrinks from snapshots: {} of {} runs continued, {} snapshots taken in \
         {:.1} s, {share:.1} % of their guest clock skipped",
        st.continued, st.runs, st.taken, st.snap_secs
    );
    if st.checked > 0 {
        line.push_str(&format!(
            "; {} compared with their runs from S1, {} differed",
            st.checked,
            st.differs.len()
        ));
    }
    eprintln!("{line}");
    let doc = json!({
        "runs": st.runs,
        "continued": st.continued,
        "taken": st.taken,
        "snap_secs": (st.snap_secs * 1000.0).round() / 1000.0,
        "clock": st.clock,
        "skipped": st.skipped,
        "secs": (st.secs * 1000.0).round() / 1000.0,
        "checked": st.checked,
        "differs": st.differs.iter().map(|(t, d)| json!({"tag": t, "what": d})).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(
        out.join("shrink-snapshots.json"),
        serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n",
    );
}

/// What a result in `$HYDO_EXPLORE_CACHE` is a function of, besides its schedule and the
/// fingerprint epoch (which every entry carries): the image's bytes and the engine that ran it
/// (docs/design/ci.md section 7.2). Until this key the cache was keyed by the image's *path* and
/// the engine's options, so two images at one path, or two engines, shared entries.
fn cache_identity(cx: &Cx) -> (String, String) {
    let image = hydo_engine::image::sha256_file_once(&cx.image_file())
        .map(|s| format!("sha256:{s}"))
        .unwrap_or_else(|e| die(&format!("hydo: {}: {e}", cx.image_file().display())));
    let backend = if cx.arm() {
        "hvm"
    } else if cx.kvm {
        "kvm"
    } else {
        "hvx"
    };
    let program = if cx.arm() {
        Some(hvm::program(&cx.env.root, &cx.env.config.hvm))
    } else if cx.kvm {
        None
    } else {
        Some(hvx::program(&cx.env.root, &cx.env.config.engine))
    };
    let args = cx.engine_args();
    let host = match backend {
        // Milestone 494 (tentative number): the module behind the configured device, so that
        // a side module's results never come from the main module's cache
        "hvx" => match hvx::device_of(&cx.env.config.engine) {
            d if d.is_default() => format!("module={}", d.srcversion.as_deref().unwrap_or("?")),
            d => format!(
                "module={} dev={} name={}",
                d.srcversion.as_deref().unwrap_or("?"),
                d.path,
                d.module
            ),
        },
        _ => cache_host_key(
            hydo_engine::host_cpu(),
            backend == "kvm" && hydo_engine::kvm::portable_fp(&args),
        ),
    };
    let engine = cache_engine_key(backend, &program_ids(program.as_deref()), &host, &args);
    (image, engine)
}

/// The host part of the result cache's key for the KVM and Mac engines: the CPU's vendor and
/// model. On Intel a KVM fingerprint of the host's form held for one CPU model only (0.3.2's
/// runs on a Xeon 8370C, a Xeon 6975P-C and an i7-13700HX), so a cached result of another model
/// must not stand for this one. With the KVM engine's portable fingerprints (`portable`,
/// Milestone 460, tentative number) a run gives one fingerprint on every AMD and Intel host, so
/// the key names that form instead of the CPU, and a result cached on either vendor stands for
/// the other.
pub fn cache_host_key(cpu: Option<(String, String)>, portable: bool) -> String {
    if portable {
        return "cpu=portable".into();
    }
    format!(
        "cpu={}",
        cpu.map(|c| format!("{} {}", c.0, c.1))
            .unwrap_or_else(|| "?".into())
    )
}

/// The engine part of the result cache's key (one string, so that an older cache file's entries,
/// keyed by the engine's options alone, never match).
pub fn cache_engine_key(backend: &str, programs: &str, host: &str, args: &[String]) -> String {
    format!(
        "backend={backend} programs={programs} {host} args={}",
        args.join(" ")
    )
}

/// The first 16 hex digits of the sha256 of this program and of the engine program (when the
/// engine is a program of its own): the engine's code runs in one of them.
fn program_ids(engine: Option<&Path>) -> String {
    let id = |p: &Path| {
        hydo_engine::image::sha256_file(p)
            .map(|s| s[..16].to_string())
            .unwrap_or_else(|_| "-".into())
    };
    let me = std::env::current_exe()
        .map(|p| id(&p))
        .unwrap_or_else(|_| "-".into());
    match engine.filter(|p| p.is_file()) {
        Some(p) => format!("{me}+{}", id(p)),
        None => me,
    }
}

/// The pool size and the snapshot store (docs/PERF-RUN-COST.md section 7): a worker holds its VM
/// (guest RAM plus the image copied into kernel memory) and, in memory, S0 and S1 (twice RAM and
/// the data partition, here estimated by the image size).
/// The third value is how many workers may boot at once (0: any number; Milestone 335), the
/// fourth which of them start from the memory the first ones use ([`pool::MemGate`]).
fn size_pool(
    cx: &Cx,
    engine: &dyn Engine,
    mut spec: BootSpec,
    plan: Option<HvxPlan>,
) -> (usize, BootSpec, usize, pool::MemGate) {
    let img_mib = std::fs::metadata(&spec.image)
        .map(|m| m.len() >> 20)
        .unwrap_or(0);
    let ram = cx.ram_mib as u64;
    let per_files = ram + img_mib + 256;
    let data = data_partition_mib(&spec.image).unwrap_or(img_mib);
    let mut per_mem = per_files + 2 * (ram + data);
    // Milestone 516 (tentative number): a pool with one VM made ahead counts each worker's VM
    // and its S0 and S1 once, and keeps two more VMs free
    let (per_one, keep_one) = (per_files + ram + data, 2 * (ram + img_mib) + 1024);
    let keep_each = ram + img_mib + 1024;
    // Milestone 525 (tentative number): a worker that resets its VM in place holds one VM, and
    // S0 and S1 once; one more VM and 1 GiB stay free
    if plan.is_some_and(|p| p.one_ahead || p.reuse) {
        per_mem = per_one;
    }
    let avail = hydo_engine::available_mib();
    let hvx = cx.ex.backend == Backend::Hvx;
    let threads = thread_measure();
    let free = threads.free();
    // what the machine line names: the estimate of the pool the machine would have
    let machine_one = plan.is_some_and(|p| p.machine_one_ahead);
    let reuse = plan.is_some_and(|p| p.reuse);
    let estimate = if hvx {
        hydo_engine::WorkerMemory {
            shared: 0,
            per_worker: if machine_one || reuse {
                per_one
            } else {
                per_files + 2 * (ram + data)
            },
        }
    } else {
        engine.worker_memory(&spec)
    };
    let machine = if let Some(p) = plan {
        p.machine
    } else if hvx {
        hvx_workers(threads.hw, avail, per_mem, ram + img_mib).min(free)
    } else {
        engine.max_workers(&spec).min(free)
    };
    let n = cx.a.workers.unwrap_or(machine);
    // Milestone 500 (tentative number): on KVM the workers past the engine's estimate start when
    // the memory the first ones use leaves room for them, up to the free hardware threads
    let scripted = cx.env.config.pool.scripted_engine.is_some();
    // Milestone 525 (tentative number): on hvx with in-place reuse, from what the first ones'
    // engines say they hold beside their VMs ([`pool::hvx_extras`])
    let (mem, gated) = match avail {
        Some(av)
            if cx.a.workers.is_none()
                && !scripted
                && engine.kind() == hydo_engine::EngineKind::Kvm
                && free > n =>
        {
            (pool::MemGate::new(n, free - n, av), free)
        }
        Some(av) if cx.a.workers.is_none() && !scripted && hvx && reuse && free > n => {
            (pool::MemGate::hvx(n, free - n, av, ram + img_mib), free)
        }
        _ => (pool::MemGate::default(), n),
    };
    let fits = avail.is_some_and(|m| m >= n as u64 * per_mem);
    let memory = hvx && fits;
    // M179: a guest may have 8 GiB; say it before the workers fail to make their VMs. The
    // scripted engine of the tests makes no VM, so a busy CI machine does not stop its runs.
    if let (false, Err(e)) = (scripted, hydo_engine::guest_fits(ram)) {
        match &cx.env.memory_hint {
            Some(h) => die(&format!("explore: {e}. {h}")),
            None => die(&format!("explore: {e}")),
        }
    }
    // what one worker holds: its VM, and on hvx S0 and S1 in memory too (the hvx engine keeps
    // them there whatever the store says) and the image copied into kernel memory. The Mac and
    // KVM engines load the image into the guest's RAM, which they map as plain memory that the
    // host gives page by page as the guest touches it (Milestone 316: on a Mac a 4096 MiB guest
    // was said to need 4831 MiB, its 479 MiB image counted beside its RAM, and the run fitted)
    // Milestone 335: the Mac engine's workers share the snapshots' RAM bases and each holds the
    // pages its runs write (hydo_engine::hvm::worker_memory, docs/design/mac-cow.md)
    let need = if hvx {
        hydo_engine::WorkerMemory {
            shared: 0,
            per_worker: per_mem,
        }
    } else if engine.kind() == hydo_engine::EngineKind::Hvm
        && engine.worker_memory(&spec).shared > 0
    {
        engine.worker_memory(&spec)
    } else {
        hydo_engine::WorkerMemory {
            shared: 0,
            per_worker: ram + 256,
        }
    };
    if let Some(av) = avail.filter(|&m| m < need.total(n)) {
        let shared = if need.shared > 0 {
            format!(
                " ({} MiB of snapshots that the workers share, and {} MiB per worker)",
                need.shared, need.per_worker
            )
        } else {
            String::new()
        };
        eprintln!(
            "warning: {n} worker{} with {ram} MiB guests may use up to about {} MiB{shared} as \
             the guests touch their memory, and this machine has {av} MiB free or reclaimable \
             now: if a worker cannot make its VM, run with --workers {}",
            if n == 1 { "" } else { "s" },
            need.total(n),
            need.fit(av)
        );
    }
    // a Mac engine worker holds all of its guest's RAM until its first snapshot: only as many
    // boot at once as fit beside what the others need while they run
    let boots = match avail {
        Some(av) if need.shared > 0 => {
            let extra = (ram + 256).saturating_sub(need.per_worker).max(1);
            (av.saturating_sub(need.total(n)) / extra).clamp(1, n.max(1) as u64) as usize
        }
        _ => 0,
    };
    if memory {
        spec.snapshots = SnapshotStore::Memory;
    }
    eprintln!(
        "pool: {n} worker{}{}{}, snapshots {}{}{}",
        if n == 1 { "" } else { "s" },
        if cx.a.workers.is_some() {
            ""
        } else {
            " (sized from this machine)"
        },
        if gated > n {
            format!(
                ", up to {} more when the memory of the first allows",
                gated - n
            )
        } else {
            String::new()
        },
        if memory { "in memory" } else { "in files" },
        if boots > 0 && boots < n {
            format!(", {boots} booting at once")
        } else {
            String::new()
        },
        if plan.is_some_and(|p| p.one_ahead) {
            ", one VM made ahead between them"
        } else {
            ""
        }
    );
    // Milestone 508 (tentative number): with --workers, what the pool would be without it, so a
    // run held to one VM still shows the machine's measures
    if cx.a.workers.is_some() && !scripted {
        let kvm = engine.kind() == hydo_engine::EngineKind::Kvm;
        eprintln!(
            "{}",
            machine_line(
                threads,
                machine,
                avail,
                estimate,
                match (hvx, machine_one) {
                    (false, _) => 0,
                    (true, true) => keep_one,
                    (true, false) => keep_each,
                },
                if (kvm || reuse) && free > machine {
                    free - machine
                } else {
                    0
                }
            )
        );
    }
    (gated.max(1), spec, boots, mem)
}

/// How an hvx pool makes its VMs ahead (Milestone 516, tentative number).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HvxPlan {
    /// The workers this machine gives without `--workers`.
    machine: usize,
    /// Those workers make one VM ahead between them.
    machine_one_ahead: bool,
    /// This pool's workers make one VM ahead between them ([`hvx_ahead_word`]), not one each.
    one_ahead: bool,
    /// The workers' engines keep one VM each and reset it in place for every run (Milestone
    /// 525, tentative number; [`hvx_reuses`]): none makes a VM ahead after its first run's.
    reuse: bool,
}

/// Whether an hvx pool's engines reset their VMs in place (`HYDO_HVX_REUSE`, on unless `0`
/// since Milestone 525, tentative number): an engine does so for a guest with one vCPU and
/// without coverage tracing.
fn hvx_reuses(env: &hydo_config::Env, vcpus: i64) -> bool {
    use hydo_config::registry::{HVX_EXPLORE_PT_ELF, HVX_EXPLORE_PT_RANGES, HVX_PT_TRACE_VM};
    vcpus == 1
        && env.not_0(HYDO_HVX_REUSE)
        && !env.is_set(HVX_PT_TRACE_VM)
        && env.nonempty(HVX_EXPLORE_PT_ELF).is_none()
        && env.nonempty(HVX_EXPLORE_PT_RANGES).is_none()
}

/// The plan of an hvx pool on `free` free hardware threads with `avail` MiB available, for a
/// guest of `ram` MiB, an image of `img` MiB with a data partition of `data` MiB, and the
/// `--workers` asked for (Milestone 516, tentative number).
///
/// Each worker's engine makes its next VM while a run runs, so a worker holds two VMs at moments
/// (Milestone 508 counts it with S0 and S1 twice, beside one more VM and 1 GiB). When the pool's
/// workers make one VM ahead between them instead, a worker holds one VM, and S0 and S1 as their
/// pages that are not zero (counted once), beside two more VMs (the one made ahead, and an old
/// one that a helper thread tears down) and 1 GiB. The pool takes that way when it gives more
/// workers. Measured on the bare-metal machine (seeds 1-40, twice each), 4 workers of the
/// four-service stack with one VM ahead took 186 s and 218 s and left at least 7,640 MiB
/// available; 3 workers with a VM ahead each took 223 s and 260 s and left 5,554 MiB. With
/// `--workers N`, a pool of more workers than each can make a VM ahead for makes one between
/// them. A single worker always makes its own.
///
/// Milestone 525 (tentative number): when the engines reset their VMs in place (`reuse`), a
/// worker holds one VM, and S0 and S1 once, beside one more VM (a starting worker's boot VM)
/// and 1 GiB; no VM is made ahead after each worker's first. The pool's memory gate then starts
/// more workers from what the first ones' engines say they hold ([`pool::hvx_extras`]).
fn hvx_plan(
    free: usize,
    avail: Option<u64>,
    ram: u64,
    img: u64,
    data: u64,
    asked: Option<usize>,
    reuse: bool,
) -> HvxPlan {
    let vm = ram + img;
    let fit = |per: u64, keep: u64| {
        avail.map_or(usize::MAX, |m| {
            (m.saturating_sub(keep) / per.max(1)) as usize
        })
    };
    if reuse {
        return HvxPlan {
            machine: free.min(fit(vm + 256 + ram + data, vm + 1024)).max(1),
            machine_one_ahead: false,
            one_ahead: false,
            reuse: true,
        };
    }
    let each = fit(vm + 256 + 2 * (ram + data), vm + 1024);
    let one = fit(vm + 256 + ram + data, 2 * vm + 1024);
    let (e, o) = (free.min(each).max(1), free.min(one).max(1));
    let machine_one_ahead = o > e;
    HvxPlan {
        machine: if machine_one_ahead { o } else { e },
        machine_one_ahead,
        one_ahead: match asked {
            Some(n) => n > 1 && n > each,
            None => machine_one_ahead,
        },
        reuse: false,
    }
}

/// The word that gives an hvx pool's engines one VM made ahead between them (Milestone 516,
/// tentative number): `HYDO_HVX_PREPARE_LOCK` names a file in the output folder, made here so
/// that the user owns it. A worker's engine that makes a VM ahead holds the file's lock until a
/// run takes that VM; then another worker makes the next one.
fn hvx_ahead_word(out: &Path) -> String {
    let lock = out.join(".vm-ahead.lock");
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock);
    format!(
        "{}={}",
        hydo_config::registry::HYDO_HVX_PREPARE_LOCK,
        lock.display()
    )
}

/// The hvx pool's workers by memory (Milestone 508, tentative number): the workers whose estimate
/// `per_mem` fits into `avail` MiB beside one more VM (`vm_mib`, the guest RAM and the image) and
/// 1 GiB, at most `threads`, at least 1. A worker's engine makes its next VM while a run runs and
/// tears its last one down on a helper thread, so at moments the workers hold more than the
/// estimate. On the bare-metal machine 4 workers of the four-service stack (estimate 6,657 MiB
/// each) left 2,488 MiB of 30,440 MiB available at their lowest; the estimate kept no room for that.
fn hvx_workers(threads: usize, avail: Option<u64>, per_mem: u64, vm_mib: u64) -> usize {
    let by_mem = avail
        .map(|m| (m.saturating_sub(vm_mib + 1024) / per_mem.max(1)) as usize)
        .unwrap_or(threads);
    threads.min(by_mem).max(1)
}

/// The line that says how many workers the pool would have without `--workers` (`machine`): the
/// free hardware threads, the available memory and the workers the engine's estimate fits into
/// it beside `keep` MiB (hvx: [`hvx_workers`]), and on KVM the workers that the memory gate may
/// add (`gate`, Milestone 500).
fn machine_line(
    threads: Threads,
    machine: usize,
    avail: Option<u64>,
    estimate: hydo_engine::WorkerMemory,
    keep: u64,
    gate: usize,
) -> String {
    let s = |k: usize| if k == 1 { "" } else { "s" };
    let mem = match avail {
        Some(av) => {
            let fit =
                (av.saturating_sub(estimate.shared + keep) / estimate.per_worker.max(1)) as usize;
            let shared = if estimate.shared > 0 {
                format!(" beside {} MiB that they share", estimate.shared)
            } else if keep > 0 {
                format!(" beside {keep} MiB kept free")
            } else {
                String::new()
            };
            format!(
                "{av} MiB available hold {fit} worker{} of {} MiB each{shared}",
                s(fit),
                estimate.per_worker
            )
        }
        None => "the available memory is unknown".into(),
    };
    let more = if gate > 0 {
        format!(", and up to {gate} more when the memory of the first allows")
    } else {
        String::new()
    };
    format!(
        "pool: without --workers this machine would have {machine} worker{}{more}: {} of {} \
         hardware threads are free ({} busy), and {mem}",
        s(machine),
        threads.free(),
        threads.hw,
        threads.busy
    )
}

/// The size of a hydo image's data partition (the second MBR entry; hydo-build puts the root at
/// LBA 2048 and the data partition after it), which a worker keeps twice in memory (S0, S1).
fn data_partition_mib(image: &Path) -> Option<u64> {
    use std::io::Read;
    let mut mbr = [0u8; 512];
    std::fs::File::open(image).ok()?.read_exact(&mut mbr).ok()?;
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return None;
    }
    let e = 446 + 16;
    let sectors = u32::from_le_bytes([mbr[e + 12], mbr[e + 13], mbr[e + 14], mbr[e + 15]]) as u64;
    (sectors > 0).then_some((sectors * 512) >> 20)
}

/// The hardware threads this pool may use: the performance cores on Apple Silicon (an efficiency
/// core runs a guest at a fraction of the speed), else every hardware thread; minus what the
/// machine is already running ([`busy_threads`]: the test machines are shared by several
/// sessions, and a pool sized past them slows every run down). At least 1.
pub fn free_threads() -> usize {
    thread_measure().free()
}

/// The hardware threads a pool may use and how many of them other programs keep busy
/// ([`free_threads`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Threads {
    pub hw: usize,
    pub busy: usize,
}

impl Threads {
    /// The threads left to the pool, at least 1.
    pub fn free(&self) -> usize {
        self.hw.saturating_sub(self.busy).max(1)
    }
}

/// The parts of [`free_threads`]: the hardware threads (on a Mac its performance cores) and
/// the busy ones ([`busy_threads`]).
pub fn thread_measure() -> Threads {
    let mut threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    if cfg!(target_os = "macos") {
        if let Some(p) = std::process::Command::new("sysctl")
            .args(["-n", "hw.perflevel0.logicalcpu"])
            .output()
            .ok()
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse::<usize>()
                    .ok()
            })
        {
            threads = threads.min(p.max(1));
        }
    }
    Threads {
        hw: threads,
        busy: busy_threads(),
    }
}

/// The hardware threads that other programs keep busy: the 1-minute load average, but at most
/// the threads that were busy over the last 0.3 s ([`busy_now`]; on Linux since Milestone 500,
/// on macOS since Milestone 504, tentative number).
///
/// Milestone 500 (tentative number): the load average follows a build for minutes after it
/// ends. On a CI runner of 4 threads `hydo explore` started 1 s after `cargo build` and `hydo
/// build` saw a load of 4.2 and took 1 worker, on a machine with nothing else to run; the
/// exploration took twice as long as with 4 workers. A program that runs now, such as another
/// session's VM, is busy in both measures, so the pool still leaves it its threads.
fn busy_threads() -> usize {
    let mut load = [0f64; 3];
    // SAFETY: getloadavg writes at most 3 doubles into the array it is given.
    let n = unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    let load1 = (n >= 1).then_some(load[0]);
    busy_of(load1, busy_now(std::time::Duration::from_millis(300)))
}

/// The busy threads from the 1-minute load average and the threads busy now: the smaller of the
/// two that are known, rounded; 0 when neither is.
fn busy_of(load1: Option<f64>, now: Option<f64>) -> usize {
    let b = match (load1, now) {
        (Some(l), Some(n)) => l.min(n),
        (Some(x), None) | (None, Some(x)) => x,
        (None, None) => 0.0,
    };
    b.max(0.0).round() as usize
}

/// The hardware threads busy over `over`, from two reads of the CPUs' times ([`cpu_sample`]):
/// the share of the CPUs' time that was not idle, times the CPUs counted. None where the times
/// cannot be read.
fn busy_now(over: std::time::Duration) -> Option<f64> {
    let read = cpu_sample;
    let a = read()?;
    std::thread::sleep(over);
    let b = read()?;
    let total = b.1.saturating_sub(a.1);
    (total > 0).then(|| b.0.saturating_sub(a.0) as f64 / total as f64 * b.2 as f64)
}

/// The busy and total time of all CPUs, and how many CPUs: on Linux from `/proc/stat`
/// ([`cpu_times`]), on macOS from the kernel's ticks of each processor ([`mac_times`]).
fn cpu_sample() -> Option<(u64, u64, usize)> {
    #[cfg(target_os = "macos")]
    {
        mac_ticks().map(|t| mac_times(&t))
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|t| cpu_times(&t))
    }
}

/// Milestone 504 (tentative number): each processor's ticks in user, system, idle and nice time
/// (`host_processor_info` with `PROCESSOR_CPU_LOAD_INFO`). The Mac's pool counted busy threads by
/// the load average alone, which follows a build for minutes after it ends.
#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc's mach_task_self: the mach2 crate is not a dependency
fn mac_ticks() -> Option<Vec<[u32; 4]>> {
    let mut cpus: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut count: libc::mach_msg_type_number_t = 0;
    // SAFETY: host_processor_info fills the three out-parameters; on success `info` points to
    // `count` integers that the kernel allocated in this task, `cpus` rows of CPU_STATE_MAX ticks,
    // which are copied and then given back with vm_deallocate.
    unsafe {
        let r = libc::host_processor_info(
            libc::mach_host_self(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut cpus,
            &mut info,
            &mut count,
        );
        if r != libc::KERN_SUCCESS || info.is_null() {
            return None;
        }
        let n = libc::CPU_STATE_MAX as usize;
        let all = std::slice::from_raw_parts(info, count as usize);
        let rows: Vec<[u32; 4]> = all
            .chunks_exact(n)
            .take(cpus as usize)
            .map(|c| {
                let t = |k: libc::c_int| c[k as usize] as u32;
                [
                    t(libc::CPU_STATE_USER),
                    t(libc::CPU_STATE_SYSTEM),
                    t(libc::CPU_STATE_IDLE),
                    t(libc::CPU_STATE_NICE),
                ]
            })
            .collect();
        libc::vm_deallocate(
            libc::mach_task_self(),
            info as libc::vm_address_t,
            count as libc::vm_size_t * std::mem::size_of::<libc::integer_t>(),
        );
        Some(rows)
    }
}

/// The busy and total ticks of processors given as user, system, idle and nice ticks each, and
/// how many: busy is all but idle.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mac_times(rows: &[[u32; 4]]) -> (u64, u64, usize) {
    let total: u64 = rows.iter().flatten().map(|&t| t as u64).sum();
    let idle: u64 = rows.iter().map(|r| r[2] as u64).sum();
    (total - idle, total, rows.len().max(1))
}

/// `/proc/stat`'s busy and total time of all CPUs (in its ticks), and how many CPUs it lists:
/// busy is every column of the `cpu` line but idle and iowait. The guest columns are already in
/// user and nice, so they are not added again.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn cpu_times(stat: &str) -> Option<(u64, u64, usize)> {
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .map(|x| x.parse().ok())
        .collect::<Option<_>>()?;
    if v.len() < 4 {
        return None;
    }
    let total: u64 = v.iter().take(8).sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    let cpus = stat
        .lines()
        .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .count();
    Some((total.saturating_sub(idle), total, cpus.max(1)))
}

fn tag_items(cx: &Cx, seeds: &[i64], points: &[S]) -> Vec<(String, String)> {
    seeds
        .iter()
        .zip(points)
        .map(|(i, s)| {
            (
                format!("seed-{i}"),
                cx.render(&cx.ex.add_point_streams(s.clone(), *i as u64)),
            )
        })
        .collect()
}

fn run(mut cx: Cx) -> i32 {
    let _ = std::fs::create_dir_all(&cx.out);
    if cx.a.search.as_deref() == Some("state") {
        if cx.steer.is_some() || cx.a.sweep.is_some() || cx.a.schedule.is_some() {
            die("hydo explore: --search state goes with a seeded exploration (--seeds), without --steer, --sweep or --schedule");
        }
        // the snapshots live in one engine process (docs/design/state-search.md)
        if cx.a.workers.is_some_and(|w| w != 1) {
            eprintln!("hydo explore: --search state runs on one worker (its snapshots live in that engine)");
        }
        cx.a.workers = Some(1);
    }
    cx.ev = Events::create(&cx.out.join(hydo_results::EVENTS));
    let t0 = Instant::now();
    let pool = make_pool(&cx);
    let image_sha = cx.image_sha_thread();
    cx.ev.write(&cx.start_record(pool.workers()));
    // Milestone 394: the map of every function, and the live page while the runs go on
    if let Some(plan) = pool.host.contracts.as_ref() {
        if let Err(e) = crate::funcs::write_map(plan, &cx.out) {
            eprintln!(
                "hydo explore: {}: {e}",
                cx.out.join(crate::funcs::MAP_FILE).display()
            );
        }
    }
    if cx.a.live {
        let against = cx.a.live_against.as_deref().map(std::path::Path::new);
        // Milestone 397: the showcase page, and the entry points of its flow
        let entries = cx.a.live_entries.as_ref().and_then(|f| {
            std::fs::read_to_string(f)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
        });
        let opts = crate::live::Opts {
            showcase: cx.a.showcase,
            entries,
            ..Default::default()
        };
        let port = cx.a.port.unwrap_or(crate::live::PORT);
        match crate::live::start_with(&cx.out, port, against, opts) {
            Ok(url) => eprintln!(
                "hydo explore: the live map of the code the runs reach is at {url} (it stops \
                 with the exploration)"
            ),
            Err(e) => eprintln!("hydo explore: --live: {e}"),
        }
    }
    if let Some(first) = cx.a.first_run.clone() {
        if !first_run(&cx, &pool, &first) {
            pool.close();
            return crate::FIRST_RUN_STOPPED;
        }
    }
    if let Some(sch) = cx.a.schedule.clone() {
        let res = pool.run_all(&[("manual".to_string(), sch.clone())], true);
        let r = &res["manual"].1;
        println!("{}", dumps_line(&Value::Object(results::public(r))));
        let mut run = cx.run_record("manual", &sch, r, role::MANUAL);
        run.class = cx.manual_class(&sch);
        cx.ev.write(&run);
        let summary = Summary {
            schedules: 1,
            failures: (run.verdict.kind != "ok") as u64,
            total_wall_s: Some(round1(t0.elapsed().as_secs_f64())),
            ..Summary::default()
        };
        cx.ev.write(&End {
            summary: summary.clone(),
            ..End::default()
        });
        let doc = cx.exploration(pool.workers(), summary, join_sha(image_sha));
        let _ = hydo_results::write_document(&cx.out.join(hydo_results::EXPLORATION_DOC), &doc);
        pool.close();
        return 0;
    }
    if cx.a.sweep.as_deref() == Some("turns") {
        let code = turn_sweep(&cx, &pool, t0, image_sha);
        pool.close();
        return code;
    }
    let (seeds, items, pre_res, fc_info, labels, steer) = match &cx.a.sweep {
        Some(sw) => {
            if let Some(sp) = &cx.ex.space {
                if let Err(e) = sp.check_sweep(sw) {
                    pool.close();
                    die(&e);
                }
            }
            let (points, items, pre, info) = if sw == "freeze" && cx.a.fc_adaptive {
                match fc::adaptive(&cx.ex, &pool, &cx.a, &cx.out, &cx.ev) {
                    Ok(o) => {
                        let mut fs = Map::new();
                        fs.insert("summary".into(), Value::Object(o.info.clone()));
                        for (k, v) in o.doc {
                            fs.insert(k, v);
                        }
                        (o.points, Some(o.items), Some(o.res), Some((o.info, fs)))
                    }
                    Err(e) => {
                        pool.close();
                        die(&e)
                    }
                }
            } else {
                let p = if sw == "freeze" {
                    fc::freeze_sweep(&cx.ex, &pool, &cx.a, &cx.out, &cx.ev)
                } else {
                    cx.ex.sweep(sw)
                };
                match p {
                    Ok(p) => (p, None, None, None),
                    Err(e) => {
                        pool.close();
                        die(&e)
                    }
                }
            };
            let seeds: Vec<i64> = (1..=points.len() as i64).collect();
            let items = items.unwrap_or_else(|| {
                tag_items(
                    &cx,
                    &seeds,
                    &points.iter().map(|p| p.1.clone()).collect::<Vec<_>>(),
                )
            });
            let labels: Vec<String> = points.iter().map(|p| p.0.clone()).collect();
            if sw == "freeze" && cx.a.sweep_dry {
                let t: String = seeds
                    .iter()
                    .zip(&items)
                    .map(|(i, (_, t))| format!("seed-{i} {t}\n"))
                    .collect();
                let _ = std::fs::write(cx.out.join("points.txt"), t);
                pool.close();
                println!("{}", dumps_line(&json!({"points": points.len()})));
                return 0;
            }
            (seeds, items, pre, info, Some(labels), None)
        }
        None => {
            let (lo, hi) = cx
                .a
                .seeds
                .split_once('-')
                .and_then(|(l, h)| {
                    Some((l.trim().parse::<i64>().ok()?, h.trim().parse::<i64>().ok()?))
                })
                .unwrap_or_else(|| die(&format!("hydo explore: --seeds {}: lo-hi", cx.a.seeds)));
            let seeds: Vec<i64> = (lo..=hi).collect();
            if cx.ex.more_faults && cx.ex.cf_range.is_none() {
                let r = measure_cf_range(&cx, &pool);
                match r {
                    Some(r) => {
                        eprintln!("cf= range (measured with cfn): {}-{}", r.0, r.1);
                        cx.ex.cf_range = Some(r);
                    }
                    None => {
                        pool.close();
                        die("hydo explore: --cf-range auto: no FLUSH count from the cfn probe (see worker-*.err)");
                    }
                }
            }
            if cx.a.protocol_cover {
                cx.ex.pf_cover = Some(protocol_cover(&cx, &pool));
            }
            if cx.steer.is_some() {
                let (seeds, items, pre, info) = steer_search(&cx, &pool, &seeds);
                (seeds, items, Some(pre), None, None, Some(info))
            } else if cx.a.search.as_deref() == Some("state") {
                let (seeds, items, pre) = state_search(&cx, &pool, &seeds);
                (seeds, items, Some(pre), None, None, None)
            } else {
                let items: Vec<(String, String)> = seeds
                    .iter()
                    .map(|sd| {
                        let s = cx
                            .ex
                            .compose_seed(&cx.a.strategy, *sd as u64, cx.a.durable_only);
                        (format!("seed-{sd}"), cx.render(&s))
                    })
                    .collect();
                (seeds, items, None, None, None, None)
            }
        }
    };
    explore(
        &cx,
        pool,
        t0,
        Inputs {
            seeds,
            items,
            pre_res,
            fc_info,
            labels,
            image_sha,
            steer,
        },
    )
}

/// The run numbers, the tags and schedules, the results and the search's records (M209).
type SteerOut = (
    Vec<i64>,
    Vec<(String, String)>,
    HashMap<String, (String, Res)>,
    SteerInfo,
);

/// What a steered search hands the flow (M209): each first run's record of the search, the
/// search's record for exploration.json and its wall time.
struct SteerInfo {
    runs: HashMap<String, hydo_results::SteerRun>,
    doc: hydo_results::SteerSearch,
    wall_s: f64,
}

/// `--steer` (M209, [`crate::steer`]): the first runs chosen round by round from the corpus of
/// the runs that came closest to failing, then handed to the flow as results (re-runs, shrinks
/// and reports as for any exploration). The run numbers are the tags' numbers (`seed-<n>`); a
/// random schedule's own seed is in its run record's `steer.drawn_seed`.
fn steer_search(cx: &Cx, pool: &Pool, seeds: &[i64]) -> SteerOut {
    use crate::steer::{self, Origin, Outcome, Params};
    let (src, goal) = cx.steer.clone().expect("--steer");
    let lo = seeds.first().copied().unwrap_or(1).max(0) as u64;
    let p = Params {
        goal,
        mix: cx.a.steer_mix as u64,
        batch: cx.a.steer_batch as usize,
        corpus: cx.a.steer_corpus as usize,
        budget: seeds.len(),
        stop: cx.a.steer_stop,
        stream_seed: steer::stream_seed(lo),
        first_seed: lo,
    };
    let (source, pattern) = match &src {
        steer::Source::Sdk { .. } => ("sdk", None),
        steer::Source::Pattern { re, .. } => ("pattern", Some(re.as_str().to_string())),
    };
    eprintln!(
        "steered search: {} {} ({source}{}), {} schedules, {} mutants per 1000, rounds of {}, a corpus of {}",
        goal.map(|g| g.as_str()).unwrap_or("min (or the records' goal)"),
        src.id(),
        pattern.as_deref().map(|p| format!(" {p:?}")).unwrap_or_default(),
        p.budget,
        p.mix,
        p.batch,
        p.corpus
    );
    let t0 = Instant::now();
    let mut res: HashMap<String, (String, Res)> = HashMap::new();
    let mut fresh = |sd: u64| cx.ex.compose_seed(&cx.a.strategy, sd, cx.a.durable_only);
    // a mutant must read back, and its engine must accept it: a moved `pp=` or a grafted `tj=`
    // can make a pair hvx refuses (M208), which would only spend a run on nothing
    let kind = if cx.kvm {
        hydo_engine::EngineKind::Kvm
    } else if cx.ex.backend == Backend::Hvx {
        hydo_engine::EngineKind::Hvx
    } else {
        hydo_engine::EngineKind::Hvm
    };
    let mut render = |s: &S| {
        let t = cx.render(s);
        let accepted = hydo_schedule::Schedule::parse(&t).is_ok_and(|sc| {
            hydo_engine::refusal_on(kind, cx.vcpus as u32, cx.epoch, &sc).is_none()
        });
        let back = cx.ex.parse(&t).ok().filter(|_| accepted);
        (t, back)
    };
    let mut run = |items: &[(String, String)]| -> Vec<Outcome> {
        let got = pool.run_all(items, false);
        items
            .iter()
            .map(|(tag, text)| {
                let r = got.get(tag).map(|x| x.1.clone()).unwrap_or_default();
                let v = r
                    .get("verdict")
                    .filter(|v| !v.is_null())
                    .map(py_str)
                    .unwrap_or_else(|| "ERROR no result".into());
                let merged = merged_text(&cx.out, tag, &r);
                let (value, named) = steer::value_of(&src, goal, &[&merged, &v]);
                let failed = verdict_kind(&v) != "ok" && !hydo_engine::not_run(&v);
                eprintln!(
                    "steered search: {tag:<10} {:<9} value={}",
                    verdict_kind(&v),
                    value.map(fmt_value).unwrap_or_else(|| "none".into())
                );
                res.insert(tag.clone(), (text.clone(), r));
                Outcome {
                    value,
                    goal: named,
                    failed,
                }
            })
            .collect()
    };
    let found = steer::search(&p, &mut fresh, &mut render, &mut run);
    let wall_s = t0.elapsed().as_secs_f64();
    let mut runs = HashMap::new();
    let mut progress = Vec::new();
    let (mut random, mut mutants, mut with_value) = (0, 0, 0);
    let mut best: Option<(f64, String)> = None;
    let mut first_failure = None;
    for m in &found.made {
        let mut r = hydo_results::SteerRun {
            value: m.outcome.value,
            best: m.best,
            ..Default::default()
        };
        match &m.origin {
            Origin::Random { seed } => {
                random += 1;
                r.origin = "random".into();
                r.drawn_seed = Some(*seed);
            }
            Origin::Mutant { parent, change } => {
                mutants += 1;
                r.origin = "mutant".into();
                r.parent = Some(parent.clone());
                r.change = Some(change.clone());
            }
        }
        if let Some(v) = m.outcome.value {
            with_value += 1;
            if m.best {
                best = Some((v, m.tag.clone()));
                progress.push(hydo_results::SteerPoint {
                    run: m.run,
                    tag: m.tag.clone(),
                    value: v,
                    schedule: m.text.clone(),
                });
            }
        }
        if m.outcome.failed && first_failure.is_none() {
            first_failure = Some((m.run, m.tag.clone(), m.outcome.value));
        }
        runs.insert(m.tag.clone(), r);
    }
    match &first_failure {
        Some((n, tag, v)) => println!(
            "steered search: the first failure is run {n} ({tag}), value {}; best value {}",
            v.map(fmt_value).unwrap_or_else(|| "none".into()),
            best.as_ref()
                .map(|b| fmt_value(b.0))
                .unwrap_or_else(|| "none".into())
        ),
        None => println!(
            "steered search: no failure in {} runs; best value {}{}",
            found.made.len(),
            best.as_ref()
                .map(|b| fmt_value(b.0))
                .unwrap_or_else(|| "none".into()),
            best.as_ref()
                .map(|b| format!(" ({})", b.1))
                .unwrap_or_default()
        ),
    }
    if with_value == 0 {
        eprintln!(
            "hydo: warning: no run reported a value for {} ({}): the search was the plain exploration with extra bookkeeping; check the id or the pattern against a run's console",
            src.id(),
            source
        );
    }
    let doc = hydo_results::SteerSearch {
        id: src.id().to_string(),
        source: source.into(),
        pattern,
        goal: found.goal.as_str().into(),
        mix_permille: p.mix,
        batch: p.batch as u64,
        corpus_max: p.corpus as u64,
        stream_seed: p.stream_seed,
        runs: found.made.len() as u64,
        random,
        mutants,
        with_value,
        best: best.as_ref().map(|b| b.0),
        best_tag: best.map(|b| b.1),
        first_failure: first_failure.as_ref().map(|f| f.0),
        first_failure_tag: first_failure.as_ref().map(|f| f.1.clone()),
        first_failure_value: first_failure.and_then(|f| f.2),
        stopped: found.stopped,
        progress,
        corpus: found
            .corpus
            .iter()
            .map(|e| hydo_results::SteerPoint {
                run: e.run,
                tag: e.tag.clone(),
                value: e.value,
                schedule: e.text.clone(),
            })
            .collect(),
    };
    let n = found.made.len() as i64;
    let items = found
        .made
        .iter()
        .map(|m| (m.tag.clone(), m.text.clone()))
        .collect();
    (
        (1..=n).collect(),
        items,
        res,
        SteerInfo { runs, doc, wall_s },
    )
}

/// `--search state` (docs/design/state-search.md, [`crate::state`]): the first runs chosen round
/// by round, fresh schedules and branches from the corpus of mid-run states, then handed to the
/// flow as results (re-runs from S1, shrinks and reports as for any exploration). Each run's
/// record of the search is a line of `state-search.jsonl`. The run numbers are the tags'
/// numbers; an invalid branch (its prefix differed from its parent's) took a number but ran no VM.
fn state_search(cx: &Cx, pool: &Pool, seeds: &[i64]) -> StateOut {
    use crate::state::{self, Job, Outcome, Params, Snap};
    use std::io::Write;
    let lo = seeds.first().copied().unwrap_or(1).max(0) as u64;
    let hvx = !cx.kvm && cx.ex.backend == Backend::Hvx;
    let corpus = cx.a.state_corpus.unwrap_or(if hvx { 4 } else { 32 }) as usize;
    let snaps = cx.a.state_snaps as usize;
    // hvx keeps 8 named snapshots (S0, S1 and 6 more), KVM and the Mac 64
    let spare = if hvx {
        6usize.saturating_sub(corpus).max(1)
    } else {
        (62 - corpus).min(4 * snaps.max(1))
    };
    let p = Params {
        mix: cx.a.state_mix as u64,
        batch: state::BATCH,
        corpus,
        spare,
        rare: cx.a.state_rare as u64,
        snaps_per_run: snaps,
        budget: seeds.len(),
        stop: cx.a.state_stop,
        stream_seed: state::stream_seed(lo),
        first_seed: lo,
        steps: cx.ex.norders,
        timing: !hvx && (cx.ex.timing || cx.ex.preempt),
    };
    eprintln!(
        "state search: {} schedules, {} branches per 1000, a corpus of {} states ({} spare names), rare = seen in at most {} runs, {} snapshots per run{}",
        p.budget,
        p.mix,
        p.corpus,
        p.spare,
        p.rare,
        p.snaps_per_run,
        if p.timing { ", timing branches (br=)" } else { "" }
    );
    let t0 = Instant::now();
    let mut res: HashMap<String, (String, Res)> = HashMap::new();
    let mut fresh = |sd: u64| cx.render(&cx.ex.compose_seed(&cx.a.strategy, sd, cx.a.durable_only));
    let timing = p.timing;
    let steps = p.steps;
    let mut branch = |e: &state::Entry, fs: u64| -> Option<String> {
        let (main, br) = state::split_br(&e.text);
        let a = cx.ex.parse(&main).ok()?;
        let f = cx
            .ex
            .compose_seed(&cx.a.strategy, fs % 1_000_000_007, cx.a.durable_only);
        let b = state::branch_schedule(&a, &f, e.b, steps);
        let mut text = state::with_host_words(&cx.render(&b), &br);
        if timing {
            let words = format!(" br={}{}", e.at, state::timing_words(&cx.render(&f)));
            text = state::with_host_words(&text, &words);
        }
        // it must read back as a schedule
        hydo_schedule::Schedule::parse(&text).ok()?;
        Some(text)
    };
    let mut log = std::fs::File::create(cx.out.join("state-search.jsonl")).ok();
    let strs = |x: &Value| -> Vec<String> {
        x.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut run = |jobs: &[Job]| -> Vec<Outcome> {
        let items: Vec<(String, String, hydo_engine::SearchReq)> = jobs
            .iter()
            .map(|j| {
                let req = hydo_engine::SearchReq {
                    snap_names: j.names.clone(),
                    counts: j.counts.clone(),
                    rare: j.rare,
                    any_new: j.any_new,
                    branch_from: j.from.clone(),
                    spread: j.spread.clone(),
                };
                (j.tag.clone(), j.text.clone(), req)
            })
            .collect();
        let got = pool.run_search(&items);
        let mut outs = Vec::new();
        for j in jobs {
            let mut r = got.get(&j.tag).map(|x| x.1.clone()).unwrap_or_default();
            let st = r.remove("state").unwrap_or(Value::Null);
            let job_s = r.remove("job_s").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let v = r
                .get("verdict")
                .filter(|v| !v.is_null())
                .map(py_str)
                .unwrap_or_else(|| "ERROR no result".into());
            let invalid = st["invalid"].as_str().map(str::to_string);
            let snaps: Vec<Snap> = st["snaps"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|s| Snap {
                            name: s["name"].as_str().unwrap_or("").into(),
                            stop: s["stop"].as_u64().unwrap_or(0),
                            at: s["at"].as_u64().unwrap_or(0),
                            new: strs(&s["new"]),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let ranges: Vec<(u64, u64, u64)> = st["ranges"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| Some((x[0].as_u64()?, x[1].as_u64()?, x[2].as_u64()?)))
                        .collect()
                })
                .unwrap_or_default();
            let failed = verdict_kind(&v) != "ok" && !hydo_engine::not_run(&v) && invalid.is_none();
            let o = Outcome {
                failed,
                verdict: v.clone(),
                features: strs(&st["features"]),
                snaps,
                ranges,
                job_s,
                clock: st["clock"].as_u64().unwrap_or(0),
                invalid: invalid.clone(),
            };
            eprintln!(
                "state search: {:<9} {:<6} {:<9} {:>6.1}s clock={} snaps={} {}",
                j.tag,
                if j.from.is_some() { "branch" } else { "fresh" },
                if invalid.is_some() {
                    "invalid"
                } else {
                    verdict_kind(&v)
                },
                job_s,
                o.clock,
                o.snaps.len(),
                invalid.as_deref().unwrap_or("")
            );
            if let Some(l) = log.as_mut() {
                let line = json!({
                    "tag": j.tag,
                    "schedule": j.text,
                    "from": j.from,
                    "verdict": v,
                    "kind": verdict_kind(&v),
                    "failed": o.failed,
                    "job_s": job_s,
                    "clock": o.clock,
                    "clock0": st["clock0"],
                    "snaps": st["snaps"],
                    "features": o.features.len(),
                    "ranges": st["ranges"],
                    "invalid": invalid,
                });
                let _ = writeln!(l, "{line}");
            }
            if invalid.is_none() {
                res.insert(j.tag.clone(), (j.text.clone(), r));
            }
            outs.push(o);
        }
        outs
    };
    let found = state::search(&p, &mut fresh, &mut branch, &mut run);
    let wall = t0.elapsed().as_secs_f64();
    let (mut fresh_n, mut branch_n, mut secs) = (0, 0, 0.0);
    let mut first: Option<(usize, String, f64)> = None;
    for m in &found.made {
        secs += m.outcome.job_s;
        match m.origin {
            state::Origin::Fresh { .. } => fresh_n += 1,
            state::Origin::Branch { .. } => branch_n += 1,
        }
        if m.outcome.failed && first.is_none() {
            first = Some((m.run, m.tag.clone(), secs));
        }
    }
    let summary = json!({
        "summary": true,
        "runs": found.made.len(),
        "fresh": fresh_n,
        "branches": branch_n,
        "invalid": found.invalid,
        "invalid_why": found.invalid_why,
        "job_s": secs,
        "wall_s": wall,
        "corpus": found.corpus.len(),
        "features": found.counts.len(),
        "stopped": found.stopped,
        "first_failure_run": first.as_ref().map(|f| f.0),
        "first_failure_tag": first.as_ref().map(|f| f.1.clone()),
        "first_failure_job_s": first.as_ref().map(|f| f.2),
    });
    if let Some(l) = log.as_mut() {
        let _ = writeln!(l, "{summary}");
    }
    println!("state search: {summary}");
    let seeds: Vec<i64> = found
        .made
        .iter()
        .filter_map(|m| m.tag.strip_prefix("seed-")?.parse().ok())
        .collect();
    let items = found
        .made
        .iter()
        .map(|m| (m.tag.clone(), m.text.clone()))
        .collect();
    (seeds, items, res)
}

/// The run numbers, the tags and schedules, and the results of a state search.
type StateOut = (
    Vec<i64>,
    Vec<(String, String)>,
    HashMap<String, (String, Res)>,
);

/// A value as people read it: a whole number without a fraction.
fn fmt_value(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// `--sweep turns` (M205, [`crate::turns`]): the base schedule (`--sweep-with`, default
/// `disk=none | run`) with every turn length of a coarse grid, then the boundaries between
/// verdict kinds bisected to `--turn-resolution`, then both lengths of every boundary once more.
/// Every run is in events.jsonl (role `first`; the second runs `rerun`); exploration.json has
/// `turn_sweep` and, as its failures, the failing length of every boundary.
fn turn_sweep(cx: &Cx, pool: &Pool, t0: Instant, image_sha: ShaThread) -> i32 {
    use crate::turns::{self, Outcome};
    let (lo, hi) = turns::parse_range(&turns::range_of(&cx.a, cx.kvm)).unwrap_or_else(|e| die(&e));
    let base =
        cx.a.sweep_with
            .clone()
            .unwrap_or_else(|| "disk=none | run".to_string());
    if let Err(e) = hydo_schedule::Schedule::parse(&turns::with_q(&base, lo)) {
        die(&format!("hydo explore: --sweep-with {base:?}: {e}"));
    }
    let grid = cx.a.turn_points.max(2) as u64;
    let resolution = turns::resolution_of(&cx.a, cx.kvm);
    eprintln!(
        "turn sweep: {base:?} with q= from {lo} to {} ({grid} lengths, then bisected to {})",
        turns::amount(hi, cx.kvm),
        turns::amount(resolution, cx.kvm)
    );
    let mut res: HashMap<String, Res> = HashMap::new();
    let outcome = |tag: &str, r: &Res| {
        let v = r.get("verdict").filter(|v| !v.is_null()).map(py_str);
        Outcome {
            kind: verdict_kind(v.as_deref().unwrap_or("ERROR no result")).to_string(),
            verdict: v,
            fp: r.get("fp").filter(|v| !v.is_null()).map(py_str),
            tag: tag.to_string(),
        }
    };
    let mut run = |qs: &[u64]| -> Vec<Outcome> {
        let items: Vec<(String, String)> = qs
            .iter()
            .map(|q| (format!("q-{q}"), turns::with_q(&base, *q)))
            .collect();
        let got = pool.run_all(&items, true);
        items
            .iter()
            .map(|(tag, text)| {
                let r = got.get(tag).map(|x| x.1.clone()).unwrap_or_default();
                cx.ev.write(&cx.run_record(tag, text, &r, role::FIRST));
                let o = outcome(tag, &r);
                eprintln!(
                    "turn sweep: {tag:<12} {:<9} fp={}",
                    o.kind,
                    o.fp.as_deref().unwrap_or("None")
                );
                res.insert(tag.clone(), r);
                o
            })
            .collect()
    };
    let found = turns::search(lo, hi, grid, resolution, &mut run);
    // both lengths of every boundary once more
    let mut again: Vec<(String, String)> = Vec::new();
    for &(a, b) in &found.boundaries {
        for i in [a, b] {
            let q = found.points[i].0;
            let item = (format!("q-{q}-again"), turns::with_q(&base, q));
            if !again.contains(&item) {
                again.push(item);
            }
        }
    }
    let got = pool.run_all(&again, true);
    for (tag, text) in &again {
        let r = got.get(tag).map(|x| x.1.clone()).unwrap_or_default();
        cx.ev.write(&cx.run_record(tag, text, &r, role::RERUN));
        res.insert(tag.clone(), r);
    }
    let point = |i: usize| {
        let (q, o) = &found.points[i];
        hydo_results::TurnPoint {
            q: *q,
            schedule: turns::with_q(&base, *q),
            kind: o.kind.clone(),
            verdict: o.verdict.clone(),
            fp: o.fp.clone(),
            tag: o.tag.clone(),
        }
    };
    let mut boundaries = Vec::new();
    let mut failures = Vec::new();
    for &(a, b) in &found.boundaries {
        let (pa, pb) = (point(a), point(b));
        let reps: Vec<Reproduction> = [&pa, &pb]
            .iter()
            .map(|p| {
                let t = format!("{}-again", p.tag);
                repro_of(&t, res.get(&t))
            })
            .collect();
        let reproduced = pa.fp.is_some() && reps[0].fp == pa.fp && reps[1].fp == pb.fp;
        // the failing side of the boundary, as a failure (`hydo repro <exploration>` runs it)
        for (p, rep) in [(&pb, &reps[1]), (&pa, &reps[0])] {
            if p.kind == "ok" {
                continue;
            }
            let r = res.get(&p.tag).cloned().unwrap_or_default();
            let mut run = cx.run_record(&p.tag, &p.schedule, &r, role::FIRST);
            run.class = Some("turn-length".into());
            failures.push(Failure {
                signature: sig_key(p.verdict.as_deref().unwrap_or("")),
                reproduced: rep.fp.is_some() && rep.fp == p.fp,
                reproductions: vec![rep.clone()],
                timing_only: None,
                run,
                ..Failure::default()
            });
        }
        println!(
            "turn sweep: boundary between q={} ({}) and q={} ({}){}",
            pa.q,
            pa.kind,
            pb.q,
            pb.kind,
            if reproduced {
                ", both reproduced"
            } else {
                ", NOT REPRODUCED"
            }
        );
        println!("  {}", cx.by_hand(&pa.schedule));
        println!("  {}", cx.by_hand(&pb.schedule));
        boundaries.push(hydo_results::TurnBoundary {
            below_command: Some(cx.by_hand(&pa.schedule)),
            above_command: Some(cx.by_hand(&pb.schedule)),
            below: pa,
            above: pb,
            reproduced,
            reproductions: reps,
        });
    }
    if found.boundaries.is_empty() {
        let kind = found
            .points
            .first()
            .map(|p| p.1.kind.as_str())
            .unwrap_or("none");
        println!(
            "turn sweep: no boundary: every length from {lo} to {hi} gave {kind} ({} lengths)",
            found.points.len()
        );
    }
    if found.capped {
        println!(
            "turn sweep: stopped narrowing after {} runs (the verdict changes too often to bisect)",
            turns::MAX_RUNS
        );
    }
    let sweep = hydo_results::TurnSweep {
        base: base.clone(),
        lo,
        hi,
        grid,
        resolution,
        points: (0..found.points.len()).map(point).collect(),
        boundaries,
    };
    let nfail = sweep.points.iter().filter(|p| p.kind != "ok").count() as u64;
    let summary = Summary {
        schedules: sweep.points.len() as u64,
        failures: nfail,
        reproduced: Some(sweep.boundaries.iter().filter(|b| b.reproduced).count() as u64),
        repro_runs: Some(again.len() as u64),
        total_wall_s: Some(round1(t0.elapsed().as_secs_f64())),
        ..Summary::default()
    };
    cx.ev.write(&End {
        summary: summary.clone(),
        ..End::default()
    });
    let mut doc = cx.exploration(pool.workers(), summary, join_sha(image_sha));
    doc.turn_sweep = Some(sweep);
    doc.failures = failures;
    let _ = hydo_results::write_document(&cx.out.join(hydo_results::EXPLORATION_DOC), &doc);
    let _ = std::fs::write(cx.out.join("report.md"), md::report(&doc));
    if !cx.env.plain_end {
        println!("{}", md::summary_line(&doc));
    }
    0
}

/// explore.py `measure_cf_range` (the probe run goes into the stream).
/// `--protocol-cover` (Milestone 257, [`crate::cover`]): one probe run with a token on every
/// target in every step, then the walk over the cells, the routes the probe saw called in a step
/// first. The walk's order is in `protocol-cover.txt` of the exploration's folder.
fn protocol_cover(cx: &Cx, pool: &Pool) -> cover::Cover {
    let steps = cx.ex.cover_steps();
    let targets = &cx.ex.pf_targets;
    // a token per fake or proxy names no route, so the schedules are written here: the space's
    // restriction keeps only the targets the explorer draws
    let items: Vec<(String, String)> = cover::probe_runs(targets, steps)
        .iter()
        .enumerate()
        .map(|(i, hs)| {
            let g: Vec<String> = hs.iter().map(crate::sched::render_h).collect();
            (
                format!("{}-{}", cover::PROBE_TAG, i + 1),
                format!("disk=none dseed=0 | run {}", g.join(" ")),
            )
        })
        .collect();
    let called = if items.is_empty() {
        None
    } else {
        let res = pool.run_all(&items, true);
        let mut consoles = Vec::new();
        for (tag, text) in &items {
            if let Some((_, r)) = res.get(tag) {
                cx.ev.write(&cx.run_record(tag, text, r, role::PROBE));
            }
            consoles.extend(results::explorer_consoles(&cx.out, tag));
        }
        let texts: Vec<&str> = consoles.iter().map(|(_, t)| t.as_str()).collect();
        cover::called(&texts, targets, steps)
    };
    let c = cover::plan(targets, steps, called.as_ref());
    let line = cover::describe(&c, targets);
    eprintln!("{line}");
    let mut out = format!("{line}\n");
    for (tag, text) in &items {
        out.push_str(&format!("{tag}: {text}\n"));
    }
    for (i, cell) in c.cells.iter().enumerate() {
        let called = i < c.called_cells;
        out.push_str(&format!(
            "cell {i} (seeds {} + k*{}): {}@{}-{} {}{}\n",
            i + 1,
            c.cells.len(),
            targets[cell.target].name,
            cell.step,
            cell.step + 1,
            cell.kind,
            if called { "" } else { " (not seen called)" }
        ));
    }
    let _ = std::fs::write(cx.out.join("protocol-cover.txt"), out);
    c
}

fn measure_cf_range(cx: &Cx, pool: &Pool) -> Option<(i64, i64)> {
    let tag = "cfn-probe";
    let text = "disk=cut dseed=0 cfn | run";
    let res = pool.run_all(&[(tag.into(), text.into())], true);
    if let Some((_, r)) = res.get(tag) {
        cx.ev.write(&cx.run_record(tag, text, r, role::PROBE));
    }
    let re = regex::Regex::new(&format!(
        r"^FLUSHCUT {} target=\d+ flushes=(\d+)",
        regex::escape(tag)
    ))
    .ok()?;
    for i in 0..pool.workers() {
        let f = cx.out.join(format!("worker-{i}.err"));
        let text = std::fs::read(&f)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        for line in text.lines() {
            if let Some(c) = re.captures(line) {
                let n: i64 = c[1].parse().unwrap_or(0);
                if n > 1 {
                    return Some((1, n));
                }
            }
        }
    }
    None
}

/// One failure's record as the flow uses it (explore.py's dict: the run's result, seed,
/// schedule, class, assert_failures).
type Rec = Map<String, Value>;

fn record(cx: &Cx, sd: i64, text: &str, r: &mut Res) -> Rec {
    let tag = format!("seed-{sd}");
    let s = cx.parse(text);
    let mut rec = Map::new();
    rec.insert("seed".into(), json!(sd));
    rec.insert("schedule".into(), json!(text));
    rec.insert("class".into(), json!(cx.ex.finding_class(&s)));
    for (k, v) in r.iter() {
        rec.insert(k.clone(), v.clone());
    }
    let af = assert_failures(&cx.out, &tag, r);
    if !af.is_empty() && verdict_kind(&py_str(&r["verdict"])) == "ok" {
        let v = json!(format!(
            "VIOLATION assertion {}",
            af.iter().map(py_str).collect::<Vec<_>>().join(",")
        ));
        rec.insert("verdict".into(), v.clone());
        r.insert("verdict".into(), v);
    }
    rec.insert("assert_failures".into(), Value::Array(af));
    rec
}

/// What one shrink chain produced.
struct Shrunk {
    key: (String, String),
    rec: Rec,
    /// Every run the chain used: its candidates up to the kept ones, and the confirmations.
    log: Vec<Run>,
    /// The minimal schedule's two confirmation runs (tag, result).
    conf: [(String, Res); 2],
}

/// A shrink's test of a candidate's (verdict, result): does it still fail the same way?
type Keep<'a> = &'a dyn Fn(&str, &Res) -> bool;

/// Which shrink a run belongs to (its records' role, the signature shrunk, the seed).
struct Chain<'a> {
    role: &'a str,
    of: String,
    seed: i64,
}

impl Cx {
    fn chain_run(&self, ch: &Chain, tag: &str, text: &str, r: &Res, role: &str) -> Run {
        let mut run = self.run_record(tag, text, r, role);
        run.seed = Some(ch.seed);
        run
    }
}

/// explore.py `shrink`. Returns (minimal, its verdict, tries) and appends the runs it used.
#[allow(clippy::too_many_arguments)]
fn shrink(
    cx: &Cx,
    pool: &Pool,
    s: S,
    verdict: &str,
    log: &mut Vec<Run>,
    tjk: Option<(i64, i64)>,
    keep: Option<Keep<'_>>,
    prefix: &str,
    ch: &Chain,
    first: Option<String>,
) -> (S, String, i64) {
    let mut budget = 40;
    let (mut cur, mut cur_v, mut tries, mut rnd, mut tjk) = (s, verdict.to_string(), 0i64, 0, tjk);
    if cur.tj.is_some() {
        budget *= 3;
    }
    // a walk through the pages (Milestone 264): its actions are cut step by step, and each
    // candidate is a full run of a browser
    if cur.w.is_some() || cur.i.is_some() {
        budget *= 2;
    }
    // a walk's budget counts the runs the shrinker decided on, not every candidate of a round: a
    // walk of 72 actions has some 30 candidates a round, and the first rounds keep their first
    // candidates (the steps after the failure), so counting whole rounds ended its shrink after
    // three rounds and nine runs (Milestone 264). Every other schedule counts as explore.py did.
    let walk = cur.i.is_some();
    // Milestone 368: what the violated check said in the failure being shrunk, for the guard of
    // a shorter reaction delay; every candidate decided, so that the storage pass after the
    // rounds runs none twice
    let mut cur_text = first;
    let mut decided: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut st = RoundState {
        cur: &mut cur,
        cur_v: &mut cur_v,
        cur_text: &mut cur_text,
        tjk: &mut tjk,
        decided: &mut decided,
        log,
    };
    while tries < budget {
        let cands = cx.ex.candidates(st.cur, *st.tjk);
        if cands.is_empty() {
            break;
        }
        rnd += 1;
        let n = cands.len() as i64;
        if !walk {
            tries += n;
        }
        let (progressed, ran) = shrink_round(cx, pool, cands, keep, prefix, ch, rnd, &mut st);
        if walk {
            tries += ran;
        }
        if !progressed {
            break;
        }
    }
    // Milestone 368: a storage fault that the rounds did not leave out, because the budget ended
    // them before its turn (the Typesense onboarding: seven rounds that halved a clock step), is
    // tried alone; it names the class, so one that the failure does not need misleads
    loop {
        let cands: Vec<S> = cx
            .ex
            .storage_removals(st.cur)
            .into_iter()
            .filter(|c| !st.decided.contains(&cx.render(c)))
            .collect();
        if cands.is_empty() {
            break;
        }
        rnd += 1;
        tries += cands.len() as i64;
        if !shrink_round(cx, pool, cands, keep, prefix, ch, rnd, &mut st).0 {
            break;
        }
    }
    (cur, cur_v, tries)
}

/// What a shrink's rounds change: the schedule kept so far, its verdict, what its violated check
/// said, its tick-jitter pair, the candidates decided, and the runs used.
struct RoundState<'a> {
    cur: &'a mut S,
    cur_v: &'a mut String,
    cur_text: &'a mut Option<String>,
    tjk: &'a mut Option<(i64, i64)>,
    decided: &'a mut std::collections::HashSet<String>,
    log: &'a mut Vec<Run>,
}

/// Whether `cand` differs from `cur` by a shorter delay of one of its reactions (`A=...+<ms>`).
fn shortens_a_delay(cur: &S, cand: &S) -> bool {
    cur.a.len() == cand.a.len()
        && cur
            .a
            .iter()
            .zip(&cand.a)
            .any(|(x, y)| y.delay < x.delay && y.event == x.event && y.action == x.action)
}

/// One round of a shrink: run the candidates side by side, but decide in candidate order and
/// stop as soon as the first one that keeps the failure is known (explore.py ran the whole round
/// and then took the first one that kept it: the same candidate). Returns whether one was kept,
/// and how many were decided.
#[allow(clippy::too_many_arguments)]
fn shrink_round(
    cx: &Cx,
    pool: &Pool,
    cands: Vec<S>,
    keep: Option<Keep<'_>>,
    prefix: &str,
    ch: &Chain,
    rnd: i32,
    st: &mut RoundState<'_>,
) -> (bool, i64) {
    let items: Vec<(String, String)> = cands
        .iter()
        .enumerate()
        .map(|(i, c)| (format!("{prefix}-{rnd}-{i}"), cx.render(c)))
        .collect();
    let mut b = pool.batch_prio(&items, pool::Prio::Later);
    let mut got: HashMap<String, Res> = HashMap::new();
    let mut next = 0;
    let mut ran = 0i64;
    while let Some((tag, _, r)) = b.next_done() {
        got.insert(tag, r);
        while next < items.len() {
            let Some(r) = got.get(&items[next].0) else {
                break;
            };
            let v = py_str(&r["verdict"]);
            let mut kept = match keep {
                Some(k) => k(&v, r),
                None => same_outcome(st.cur_v, &v),
            };
            // Milestone 368 (open item 184): a shorter reaction delay is kept only when the
            // violated check says the same as before. A delay that moves into another cause's
            // window can fail the same check with other words; the earlier delay stays then.
            let text = report::first_violation_text(
                &v,
                &results::explorer_consoles(&cx.out, &items[next].0),
                r,
            );
            if kept && keep.is_none() && shortens_a_delay(st.cur, &cands[next]) {
                kept = text.is_some() && text == *st.cur_text;
            }
            let mut run = cx.chain_run(ch, &items[next].0, &items[next].1, r, ch.role);
            run.shrink = Some(ShrinkStep {
                of: ch.of.clone(),
                round: rnd as u64,
                kept,
            });
            st.log.push(run);
            st.decided.insert(items[next].1.clone());
            ran += 1;
            if kept {
                *st.cur = cands[next].clone();
                *st.cur_v = v;
                *st.cur_text = text;
                if let Some(Value::Array(t)) = r.get("tjk") {
                    *st.tjk = Some((t[0].as_i64().unwrap_or(0), t[1].as_i64().unwrap_or(0)));
                }
                b.cancel();
                return (true, ran);
            }
            next += 1;
        }
    }
    (false, ran)
}

/// The fault kinds of a schedule, for `--shrink-causes` (Milestone 225): the host part's keys
/// besides `dseed=` (the disk's class, `disk=cut`, `disk=ioerr`, `disk=lying`, when not none) and
/// the guest tokens' letters besides `W=`, with a clock step's direction (`T-` back, `T+`
/// forward, `T@` to a time), sorted and joined by spaces; `none` without a fault.
pub fn fault_kinds(text: &str) -> String {
    let (host, guest) = text.split_once('|').unwrap_or((text, ""));
    let mut ks: Vec<String> = Vec::new();
    for w in host.split_whitespace() {
        let (k, v) = w.split_once('=').unwrap_or((w, ""));
        match k {
            "dseed" => {}
            "disk" if v == "none" => {}
            "disk" => ks.push(format!("disk={}", v.split(':').next().unwrap_or(v))),
            _ => ks.push(k.to_string()),
        }
    }
    for w in guest.split_whitespace().skip(1) {
        let (k, v) = w.split_once('=').unwrap_or((w, ""));
        match k {
            "W" => {}
            "T" => {
                let d = v.split_once(':').map(|x| x.1).unwrap_or("");
                ks.push(
                    if d.starts_with('@') {
                        "T@"
                    } else if d.starts_with('-') {
                        "T-"
                    } else {
                        "T+"
                    }
                    .into(),
                );
            }
            _ => ks.push(k.to_string()),
        }
    }
    ks.sort();
    ks.dedup();
    if ks.is_empty() {
        "none".into()
    } else {
        ks.join(" ")
    }
}

fn shrink_violation(
    cx: &Cx,
    pool: &Pool,
    k: usize,
    key: (String, String),
    f: &Rec,
    cause: Option<String>,
) -> Shrunk {
    let (prefix, ma, mb) = if k == 0 {
        (
            "shrink".to_string(),
            "min-a".to_string(),
            "min-b".to_string(),
        )
    } else {
        (
            format!("shrink{}", k + 1),
            format!("min{}-a", k + 1),
            format!("min{}-b", k + 1),
        )
    };
    let ch = Chain {
        role: role::SHRINK,
        of: key.1.clone(),
        seed: f["seed"].as_i64().unwrap_or(0),
    };
    let mut log = Vec::new();
    let tjk = f
        .get("tjk")
        .and_then(Value::as_array)
        .map(|t| (t[0].as_i64().unwrap_or(0), t[1].as_i64().unwrap_or(0)));
    // Milestone 368: what the violated check said in the first run, for the delay guard
    let first = report::first_violation_text(
        &py_str(&f["verdict"]),
        &results::explorer_consoles(&cx.out, &format!("seed-{}", ch.seed)),
        f,
    );
    let (mut m, mv, n) = shrink(
        cx,
        pool,
        cx.parse(&py_str(&f["schedule"])),
        &py_str(&f["verdict"]),
        &mut log,
        tjk,
        None,
        &prefix,
        &ch,
        first,
    );
    let mut mt = cx.render(&m);
    let conf_pair = |t: &str, log: &mut Vec<Run>| {
        let r = pool.run_all_prio(
            &[(ma.clone(), t.to_string()), (mb.clone(), t.to_string())],
            pool::Prio::Later,
        );
        for tag in [&ma, &mb] {
            log.push(cx.chain_run(&ch, tag, t, &r[tag].1, role::MINIMAL));
        }
        [
            (ma.clone(), r[&ma].1.clone()),
            (mb.clone(), r[&mb].1.clone()),
        ]
    };
    let mut stable: Option<Map<String, Value>> = None;
    let conf;
    let meta = cx.compose_meta();
    match (&m.w, meta) {
        (Some(w), Some(meta)) => match compose::stable_w(w, meta) {
            Ok(sw) => {
                let mut st_map = Map::new();
                st_map.insert("stable".into(), json!(sw));
                let mut ms = m.clone();
                ms.w = Some(sw.clone());
                let st = cx.render(&ms);
                let mut c = None;
                if compose::fits(&st) {
                    let [ca, cb] = conf_pair(&st, &mut log);
                    if same_outcome(&mv, &py_str(&ca.1["verdict"])) && ca.1["fp"] == cb.1["fp"] {
                        m = ms;
                        mt = st.clone();
                        st_map.insert("stable_schedule".into(), json!(st));
                        c = Some([ca, cb]);
                    } else {
                        st_map.insert(
                            "stable_note".into(),
                            json!(format!(
                                "the resolved composition did not fail the same way ({}); the minimal schedule keeps the seed form",
                                head(&py_str(&ca.1["verdict"]), 120)
                            )),
                        );
                        st_map.insert("stable_schedule".into(), json!(st));
                    }
                } else {
                    let key = compose::key_of(&sw);
                    let mut ma2 = m.clone();
                    ma2.w = Some(format!("@{key}"));
                    st_map.insert("stable_schedule".into(), json!(cx.render(&ma2)));
                    st_map.insert(
                        "stable_note".into(),
                        json!(compose::long_composition_note(&key)),
                    );
                }
                conf = c.unwrap_or_else(|| conf_pair(&mt, &mut log));
                stable = Some(st_map);
            }
            Err(e) => {
                eprintln!("hydo-explore: the composition of {mt}: {e}");
                conf = conf_pair(&mt, &mut log);
            }
        },
        _ => conf = conf_pair(&mt, &mut log),
    }
    let mut rec = Map::new();
    rec.insert("from_seed".into(), f["seed"].clone());
    if let Some(c) = cause {
        rec.insert("fault_kinds".into(), json!(c));
    }
    rec.insert("minimal".into(), json!(mt));
    rec.insert("verdict".into(), json!(mv));
    rec.insert("tries".into(), json!(n));
    rec.insert("min_class".into(), json!(cx.ex.finding_class(&m)));
    rec.insert("min_verdict".into(), conf[0].1["verdict"].clone());
    if let (Some(st), Some(meta)) = (stable, meta) {
        let w = m.w.clone().unwrap_or_default();
        rec.insert(
            "composition".into(),
            json!(compose::describe(&w, meta).unwrap_or_default()),
        );
        rec.insert(
            "commands".into(),
            Value::Array(
                compose::commands(meta)
                    .into_iter()
                    .map(|c| json!(c.0))
                    .collect(),
            ),
        );
        let sw = py_str(&st["stable"]);
        rec.insert(
            "contents".into(),
            Value::Object(compose::contents_of(&sw, meta).unwrap_or_default()),
        );
        for (k, v) in st {
            rec.insert(k, v);
        }
    }
    Shrunk {
        key,
        rec,
        log,
        conf,
    }
}

/// explore.py `errlog_shrink` for one kind.
fn shrink_errkind(cx: &Cx, pool: &Pool, x: &shrinks::ErrChosen) -> (String, ErrorShrink, Vec<Run>) {
    let sig = x.sig.clone();
    let mut log = Vec::new();
    let keep = |_: &str, r: &Res| {
        r.get("errors_new")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|s| py_str(s) == sig))
    };
    let ch = Chain {
        role: role::ERROR_SHRINK,
        of: sig.clone(),
        seed: x.seed,
    };
    let s0 = cx.parse(&x.schedule);
    let (m, _, n) = shrink(
        cx,
        pool,
        s0,
        "",
        &mut log,
        None,
        Some(&keep),
        &format!("errshrink-{sig}"),
        &ch,
        None,
    );
    let mt = cx.render(&m);
    let (ta, tb) = (format!("errmin-a-{sig}"), format!("errmin-b-{sig}"));
    let conf = pool.run_all_prio(
        &[(ta.clone(), mt.clone()), (tb.clone(), mt.clone())],
        pool::Prio::Later,
    );
    let mut confirmations = Vec::new();
    for t in [&ta, &tb] {
        let r = &conf[t].1;
        log.push(cx.chain_run(&ch, t, &mt, r, role::ERROR_MINIMAL));
        confirmations.push(Reproduction {
            tag: Some(t.clone()),
            fp: r.get("fp").filter(|v| !v.is_null()).map(py_str),
            verdict: r.get("verdict").filter(|v| !v.is_null()).map(py_str),
            present: Some(keep("", r)),
        });
    }
    let es = ErrorShrink {
        identical: conf[&ta].1.get("fp") == conf[&tb].1.get("fp"),
        repro_command: Some(cx.by_hand(&mt)),
        minimal: mt,
        tries: n as u64,
        confirmations,
    };
    (sig, es, log)
}

/// What the main flow runs: the first runs and, for sweeps, what the sweep found already.
struct Inputs {
    seeds: Vec<i64>,
    items: Vec<(String, String)>,
    pre_res: Option<HashMap<String, (String, Res)>>,
    /// The adaptive freeze sweep's counts (as summary rows) and its whole record.
    fc_info: Option<(Map<String, Value>, Map<String, Value>)>,
    labels: Option<Vec<String>>,
    image_sha: ShaThread,
    steer: Option<SteerInfo>,
}

/// The runs again of seed `sd`'s failure: `repro-<sd>`, then `repro2-<sd>` and on.
fn repro_items(sd: i64, nrep: i64, rec: &Rec) -> Vec<(String, String)> {
    (0..nrep)
        .map(|k| {
            let tag = if k == 0 {
                format!("repro-{sd}")
            } else {
                format!("repro{}-{sd}", k + 1)
            };
            (tag, py_str(&rec["schedule"]))
        })
        .collect()
}

/// Whether every run again of seed `sd`'s failure gave its run's fingerprint and commands (as
/// [`Cx::failures_of`] judges it).
fn repeated(rec: &Rec, rep: &HashMap<String, Res>, sd: i64, nrep: i64) -> bool {
    repro_items(sd, nrep, rec).iter().all(|(tag, _)| {
        let rr = rep.get(tag);
        rr.and_then(|r| r.get("fp")) == rec.get("fp")
            && rr.and_then(|r| r.get("ctl")) == rec.get("ctl")
    })
}

/// Milestone 450 (tentative number): the line that an exploration prints when a first run
/// fails with a finding that no earlier run of it had, at once, before the other schedules and
/// the report. `disk`: the run's class is one of a failing disk (Milestone 531, tentative
/// number: [`crate::advice::failing_disk`]), and the line says that it is expected there.
pub fn new_finding_line(secs: u64, seed: i64, verdict: &str, by_hand: &str, disk: bool) -> String {
    let took = match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    };
    format!(
        "hydo explore: {took} in: a new problem in seed {seed}{}: {}; see it again: {}",
        if disk {
            ", expected under a failing disk"
        } else {
            ""
        },
        head(verdict, 200),
        by_hand.trim_matches('`')
    )
}

fn repro_of(tag: &str, r: Option<&Res>) -> Reproduction {
    let g = |k: &str| {
        r.and_then(|r| r.get(k))
            .filter(|v| !v.is_null())
            .map(py_str)
    };
    Reproduction {
        tag: Some(tag.to_string()),
        fp: g("fp"),
        verdict: g("verdict"),
        present: None,
    }
}

fn explore(cx: &Cx, pool: Pool, t0: Instant, inp: Inputs) -> i32 {
    let Inputs {
        seeds,
        items,
        pre_res,
        fc_info,
        labels,
        image_sha,
        steer,
    } = inp;
    let a = &cx.a;
    let nrep = a.repro.unwrap_or(if a.sweep.as_deref() == Some("freeze") {
        2
    } else {
        1
    });
    let pos: HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(i, (t, _))| (t.clone(), i))
        .collect();
    let mut slot: Vec<Option<(String, Res)>> = vec![None; items.len()];
    let mut fails: Vec<(Rec, Run, Option<hydo_results::KnownFinding>)> = Vec::new();
    // the (class, signature) keys seen, each with the fault kinds of the failures chosen to shrink
    let mut reps: Vec<((String, String), Vec<String>)> = Vec::new();
    let mut t_sweep = 0.0;
    let mut rep: HashMap<String, Res> = HashMap::new();
    let mut nrefused: u64 = 0;
    // `--time-limit` (stage 2 of docs/design/ci.md): only a plain seed range has one
    let limit = a.time_limit.filter(|_| pre_res.is_none());
    let planned = seeds.len();
    let mut ndone = seeds.len();
    let mut cut = false;
    // Milestone 387: every failure chosen to shrink, in chain order, and every error kind
    let mut chosen: Vec<shrinks::Chosen> = Vec::new();
    let mut echosen: Vec<shrinks::ErrChosen> = Vec::new();
    let mut first_report_s = 0.0;
    // Milestone 450 (tentative number): the seed whose failure is run again for each finding
    // key and class, and the later failures of those that are not run again (seed -> that
    // seed). A finding key alone can stand for failures of other classes (a lying disk's and a
    // power cut's `key k:# lost`): each class gets a re-run of its own (release 0.13.0's docs
    // review). The line of a new finding is printed once per finding key.
    let mut rerun_of_key: HashMap<(String, String), i64> = HashMap::new();
    // Milestone 531 (tentative number): by the finding key and whether its class is one of a
    // failing disk, so that a finding first seen with a failing disk is said again when a run
    // with an honest disk shows it
    let mut found_keys: std::collections::HashSet<(bool, String)> = Default::default();
    let mut same: BTreeMap<i64, i64> = BTreeMap::new();
    let (done, errors, res_all, failures, sha) = std::thread::scope(|sc| {
        let pool = &pool;
        let (tx, rx) = std::sync::mpsc::channel::<shrinks::Ended>();
        let mut repro_batches = Vec::new();
        let ts = Instant::now();
        let mut next = 0;
        let mut batch = if pre_res.is_none() {
            Some(pool.batch(&items, false))
        } else {
            None
        };
        let mut pre_iter = pre_res
            .map(|m| m.into_iter().collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter();
        loop {
            let d = match &mut batch {
                Some(b) => b.next_done(),
                None => pre_iter.next().map(|(t, (x, r))| (t, x, r)),
            };
            let Some((tag, text, r)) = d else { break };
            if let Some(&i) = pos.get(&tag) {
                slot[i] = Some((text, r));
            }
            // finalize every seed whose predecessors are all in, in seed order
            while next < slot.len() {
                let Some((text, r)) = slot[next].as_mut() else {
                    break;
                };
                let sd = seeds[next];
                let rec = record(cx, sd, text, r);
                let mut run = cx.run_record(&format!("seed-{sd}"), text, r, role::FIRST);
                run.seed = Some(sd);
                run.class = Some(py_str(&rec["class"]));
                run.point = labels.as_ref().and_then(|l| l.get(next).cloned());
                run.steer = steer
                    .as_ref()
                    .and_then(|s| s.runs.get(&format!("seed-{sd}")).cloned());
                let v = py_str(&rec["verdict"]);
                // a schedule the engine refused tested nothing: not a failure (M208); nor did a
                // run that the host's lack of memory ended (Milestone 420: not run), nor one
                // that a short turn made run out of host time (Milestone 461)
                let refused = hydo_engine::not_run(&v);
                if refused {
                    run.class = Some(
                        if hydo_engine::is_host_error(&v) || hydo_engine::is_host_time(&v) {
                            "not-run"
                        } else {
                            "refused"
                        }
                        .into(),
                    );
                    nrefused += 1;
                }
                cx.ev.write(&run);
                // Milestone 400: a failure of a known finding is counted, not re-run or shrunk
                let known = (verdict_kind(&v) != "ok" && !refused)
                    .then(|| cx.known_of(&run))
                    .flatten();
                if let Some(k) = known {
                    fails.push((rec, run, Some(k)));
                } else if verdict_kind(&v) != "ok" && !refused {
                    // Milestone 450 (tentative number): the finding key of the failure, for the
                    // line that says at once that a new finding was found, and for the re-runs
                    let fkey = crate::findkey::of_verdict(&run.verdict.text, &run.findings)
                        .map(|(_, _, k)| k)
                        .unwrap_or_else(|| sig_key(&v));
                    let rkey = (py_str(&rec["class"]), fkey.clone());
                    let earlier = rerun_of_key.get(&rkey).copied();
                    let disk = crate::advice::failing_disk(&py_str(&rec["class"]));
                    if found_keys.insert((disk, fkey)) {
                        eprintln!(
                            "{}",
                            new_finding_line(
                                t0.elapsed().as_secs(),
                                sd,
                                &v,
                                &cx.by_hand(&py_str(&rec["schedule"])),
                                disk
                            )
                        );
                    }
                    let key = (py_str(&rec["class"]), sig_key(&v));
                    // Milestone 328: one shrink per group of classes and signature, as before
                    // the classes of the fault families
                    let group = (
                        crate::advice::shrink_group(&key.0).to_string(),
                        key.1.clone(),
                    );
                    // --shrink-causes N (M225): later failures of a key are shrunk too while
                    // their fault kinds differ from those already chosen, up to N per key
                    let cause = fault_kinds(&py_str(&rec["schedule"]));
                    let pick = match reps.iter_mut().find(|(k, _)| *k == group) {
                        None => {
                            reps.push((group, vec![cause.clone()]));
                            true
                        }
                        Some((_, cs)) => {
                            let more = cs.len() < a.shrink_causes as usize && !cs.contains(&cause);
                            if more {
                                cs.push(cause.clone());
                            }
                            more
                        }
                    };
                    // Milestone 339: an error of the system is shrunk too (report::shrinks)
                    if pick && !a.no_shrink && report::shrinks(&v, &key.0, a.shrink_detected_damage)
                    {
                        let k = chosen.len();
                        let cause = (a.shrink_causes > 1).then_some(cause);
                        chosen.push(shrinks::Chosen {
                            k,
                            key: key.clone(),
                            seed: sd,
                            cause: cause.clone(),
                            rec: rec.clone(),
                        });
                        // Milestone 387: the shrink's runs wait in the pool's last queue, so the
                        // first runs and the re-runs come first; `--shrink-later` runs none
                        if !a.shrink_later {
                            let f = rec.clone();
                            let tx = tx.clone();
                            sc.spawn(move || {
                                let s = shrink_violation(cx, pool, k, key, &f, cause);
                                let _ = tx.send(shrinks::Ended::Chain(k, Box::new(s)));
                            });
                        }
                    }
                    // Milestone 450 (tentative number): one failure of each finding is run
                    // again; a later failure of the same finding is not, unless `--repro-each`
                    // asks for every one. A failure whose earlier one did not repeat is run
                    // again after the first runs. (A shrink of a failure that was not run again
                    // takes its own snapshots; its result is the same.)
                    match earlier {
                        Some(e) if !a.repro_each && nrep > 0 => {
                            same.insert(sd, e);
                        }
                        _ => {
                            rerun_of_key.entry(rkey).or_insert(sd);
                            repro_batches.push(pool.batch(&repro_items(sd, nrep, &rec), true));
                        }
                    }
                    fails.push((rec, run, None));
                }
                next += 1;
            }
            // the time limit: no first run after the seeds finalized so far (the cut is at a
            // seed boundary in seed order, so what was explored does not depend on which runs
            // a fast or slow machine had in flight; their results are dropped)
            if let (Some(l), Some(b)) = (limit, batch.as_mut()) {
                if !cut && next < slot.len() && t0.elapsed().as_secs_f64() >= l {
                    b.cancel();
                    cut = true;
                    eprintln!(
                        "hydo explore: --time-limit {l} s: stopped before seed {} ({} of {} seeds explored)",
                        seeds[next],
                        next,
                        seeds.len()
                    );
                }
            }
        }
        if cut {
            ndone = next;
            for s in slot.iter_mut().skip(next) {
                *s = None;
            }
        }
        let seeds = &seeds[..ndone];
        t_sweep = match &fc_info {
            Some((i, _)) => {
                i["stage1_wall_s"].as_f64().unwrap_or(0.0)
                    + i["stage2_wall_s"].as_f64().unwrap_or(0.0)
            }
            None => steer
                .as_ref()
                .map(|s| s.wall_s)
                .unwrap_or_else(|| ts.elapsed().as_secs_f64()),
        };
        let mut all: HashMap<String, (String, Res)> = HashMap::new();
        for (i, s) in slot.iter().enumerate() {
            if let Some(x) = s {
                all.insert(items[i].0.clone(), x.clone());
            }
        }
        // error-log kinds: collected once every first run is in, shrunk side by side
        let an_runs: Vec<ErrRun> = seeds
            .iter()
            .map(|sd| {
                let tag = format!("seed-{sd}");
                let (text, r) = all.get(&tag).cloned().unwrap_or_default();
                // explore.py read back consoles/<tag>.errors.json; the analysis is a pure function
                // of the consoles, the schedule and the list, so it is made again here
                let an = if has_errlog(&r) {
                    cx.known.as_ref().and_then(|k| {
                        errlog::analyse(&cx.out.join("consoles").join(&tag), &text, k)
                    })
                } else {
                    None
                };
                (json!(sd), text, an)
            })
            .collect();
        let errors = if an_runs.iter().any(|x| x.2.is_some()) {
            let agg = hydo_errors::collect(&an_runs);
            if !a.no_shrink && a.errors_shrink > 0 {
                // Milestone 339: a kind first new in a run where the system detected hydo's
                // damage is not shrunk without --shrink-detected-damage
                let damaged: Vec<i64> = fails
                    .iter()
                    .filter(|(rec, _, _)| {
                        report::detected_damage(&py_str(&rec["verdict"]), &py_str(&rec["class"]))
                    })
                    .filter_map(|(rec, _, _)| rec["seed"].as_i64())
                    .collect();
                for x in errlog::to_shrink(&agg)
                    .into_iter()
                    .filter(|x| {
                        a.shrink_detected_damage
                            || !x
                                .first_new
                                .as_ref()
                                .and_then(|f| f.0.as_i64())
                                .is_some_and(|sd| damaged.contains(&sd))
                    })
                    .take(a.errors_shrink as usize)
                {
                    let x = shrinks::ErrChosen {
                        i: echosen.len(),
                        sig: x.sig.clone(),
                        seed: x.first_new.as_ref().and_then(|f| f.0.as_i64()).unwrap_or(0),
                        schedule: x
                            .first_new
                            .as_ref()
                            .map(|f| f.1.clone())
                            .unwrap_or_default(),
                    };
                    echosen.push(x.clone());
                    if !a.shrink_later {
                        let tx = tx.clone();
                        sc.spawn(move || {
                            let e = shrink_errkind(cx, pool, &x);
                            let _ = tx.send(shrinks::Ended::Error(x.i, Box::new(e)));
                        });
                    }
                }
            }
            Some((agg, an_runs))
        } else {
            None
        };
        for mut b in repro_batches {
            while let Some((tag, _, r)) = b.next_done() {
                rep.insert(tag, r);
            }
        }
        // Milestone 450 (tentative number): the failures not run again whose earlier failure of
        // the same finding did not repeat are run again now
        let again: Vec<i64> = same
            .iter()
            .filter(|(_, e)| {
                fails
                    .iter()
                    .find(|(rec, _, _)| rec["seed"].as_i64() == Some(**e))
                    .is_some_and(|(rec, _, _)| !repeated(rec, &rep, **e, nrep))
            })
            .map(|(s, _)| *s)
            .collect();
        for sd in again {
            same.remove(&sd);
            if let Some((rec, _, _)) = fails
                .iter()
                .find(|(r, _, _)| r["seed"].as_i64() == Some(sd))
            {
                let mut b = pool.batch(&repro_items(sd, nrep, rec), true);
                while let Some((tag, _, r)) = b.next_done() {
                    rep.insert(tag, r);
                }
            }
        }
        // the re-runs, in seed order
        let failures = cx.failures_of(&fails, &rep, nrep, &same);
        // Milestone 387: the first report, before any shrink ends; then the report again as
        // each shrink ends
        let sha = image_sha.and_then(|h| h.join().ok()).flatten();
        first_report_s = t0.elapsed().as_secs_f64();
        let mut done: Vec<Option<Shrunk>> = (0..chosen.len()).map(|_| None).collect();
        let mut edone: Vec<Option<ErrDone>> = (0..echosen.len()).map(|_| None).collect();
        let fc_doc = fc_info.as_ref().map(|x| x.1.clone());
        let steer_doc = steer.as_ref().map(|s| s.doc.clone());
        let report_now = |done: &[Option<Shrunk>], edone: &[Option<ErrDone>], warn: bool| {
            let shrunk: Vec<&Shrunk> = done.iter().flatten().collect();
            let ed: Vec<&ErrDone> = edone.iter().flatten().collect();
            let d = DocIn {
                seeds,
                res_all: &all,
                rep: &rep,
                failures: &failures,
                states: shrinks::states(&failures, &chosen, done, a.shrink_later),
                shrunk: &shrunk,
                errors: errors.as_ref().map(|(g, r)| (g.as_slice(), r.as_slice())),
                edone: &ed,
                nrep,
                nrefused,
                t_sweep,
                time_limit: time_limit_of(limit, planned, seeds, cut),
                freeze_sweep: fc_doc.clone(),
                steer: steer_doc.clone(),
                sha: sha.clone(),
                first_report_s,
                warn,
            };
            let facts = PoolFacts::of(pool, seeds, &all);
            let (doc, stats) = cx.assemble(&d, &facts, crate::stats::usage(), t0);
            cx.write_reports(&doc, &stats);
            shrinks::write_unshrunk(&cx.out, &chosen, done, &echosen, edone);
        };
        report_now(&done, &edone, true);
        if let Some(f) = cx.env.first_report {
            f(&cx.out);
        }
        drop(tx);
        for e in rx {
            match e {
                shrinks::Ended::Chain(k, s) => done[k] = Some(*s),
                shrinks::Ended::Error(i, e) => edone[i] = Some(*e),
            }
            report_now(&done, &edone, false);
        }
        (done, errors.map(|(g, r)| (g, r, edone)), all, failures, sha)
    });
    let seeds: Vec<i64> = seeds[..ndone].to_vec();
    let shrunk: Vec<&Shrunk> = done.iter().flatten().collect();
    // the shrinks' runs, chain by chain (representatives by first seed, then the error kinds)
    for s in &shrunk {
        for r in &s.log {
            cx.ev.write(r);
        }
    }
    let mut ed: Vec<&ErrDone> = Vec::new();
    if let Some((_, _, edone)) = &errors {
        for x in edone.iter().flatten() {
            for r in &x.2 {
                cx.ev.write(r);
            }
            ed.push(x);
        }
    }
    for s in &shrunk {
        cx.ev.write(&cx.shrink_model(s));
    }
    report_prefix(&cx.out, &pool.prefix_stats());
    let facts = PoolFacts::of(&pool, &seeds, &res_all);
    pool.close();
    let usage = crate::stats::usage();
    let d = DocIn {
        seeds: &seeds,
        res_all: &res_all,
        rep: &rep,
        failures: &failures,
        states: shrinks::states(&failures, &chosen, &done, a.shrink_later),
        shrunk: &shrunk,
        errors: errors
            .as_ref()
            .map(|(g, r, _)| (g.as_slice(), r.as_slice())),
        edone: &ed,
        nrep,
        nrefused,
        t_sweep,
        time_limit: time_limit_of(limit, planned, &seeds, cut),
        freeze_sweep: fc_info.map(|x| x.1),
        steer: steer.map(|s| s.doc),
        sha,
        first_report_s,
        warn: false,
    };
    let (doc, stats) = cx.assemble(&d, &facts, usage, t0);
    cx.ev.write(&End {
        summary: doc.summary.clone(),
        ..End::default()
    });
    cx.write_reports(&doc, &stats);
    shrinks::write_unshrunk(
        &cx.out,
        &chosen,
        &done,
        &echosen,
        errors.as_ref().map(|x| x.2.as_slice()).unwrap_or(&[]),
    );
    if !cx.env.plain_end {
        println!("{}", md::summary_line(&doc));
    }
    0
}

/// An error kind's shrink: its signature, the shrink and the runs it used.
type ErrDone = (String, ErrorShrink, Vec<Run>);

/// One first run's error-log analysis: its seed, its schedule and the analysis.
type ErrRun = (Value, String, Option<errlog::Analysis>);

/// `--time-limit`'s record: how far the seed range got.
fn time_limit_of(
    limit: Option<f64>,
    planned: usize,
    seeds: &[i64],
    cut: bool,
) -> Option<hydo_results::TimeLimit> {
    limit.map(|l| hydo_results::TimeLimit {
        limit_s: l,
        planned: planned as u64,
        explored: seeds.len() as u64,
        explored_seeds: match (seeds.first(), seeds.last()) {
            (Some(a), Some(b)) => Some(format!("{a}-{b}")),
            _ => None,
        },
        cut,
    })
}

/// What the pool says of an exploration so far: its workers' boot, the result cache, the
/// repeats, the error paths of the first runs and the workers' time.
struct PoolFacts {
    boot: f64,
    workers: usize,
    cache_hits: usize,
    repeats: (u64, f64),
    paths: Option<hydo_results::PathCoverage>,
    ledger: Arc<std::sync::Mutex<pool::Ledger>>,
}

impl PoolFacts {
    fn of(pool: &Pool, seeds: &[i64], res_all: &HashMap<String, (String, Res)>) -> PoolFacts {
        PoolFacts {
            boot: pool.mean_boot(),
            workers: pool.workers(),
            cache_hits: *pool.cache_hits.lock().expect("lock"),
            repeats: pool.repeat_stats(),
            // the error paths of the first runs (Milestone 306)
            paths: pool
                .host
                .contracts
                .as_ref()
                .and_then(|plan| crate::paths::of_exploration(plan, seeds, res_all)),
            // Milestone 336: the workers' time, complete once the pool is closed
            ledger: pool.ledger.clone(),
        }
    }
}

/// What a report of the exploration is made of: the first runs, the failures with their
/// re-runs and the state of each one's shrink, the shrinks that ended, and the error kinds.
struct DocIn<'a> {
    seeds: &'a [i64],
    res_all: &'a HashMap<String, (String, Res)>,
    rep: &'a HashMap<String, Res>,
    failures: &'a [Failure],
    /// Each failure's shrink state ([`hydo_results::shrink_state`]).
    states: Vec<&'static str>,
    shrunk: &'a [&'a Shrunk],
    errors: Option<(&'a [errlog::Aggregate], &'a [ErrRun])>,
    edone: &'a [&'a ErrDone],
    nrep: i64,
    nrefused: u64,
    t_sweep: f64,
    time_limit: Option<hydo_results::TimeLimit>,
    freeze_sweep: Option<Map<String, Value>>,
    steer: Option<hydo_results::SteerSearch>,
    sha: Option<String>,
    first_report_s: f64,
    /// Print the warnings about the first runs (once, with the first report).
    warn: bool,
}

impl Cx {
    /// The failures in seed order, each with its re-runs (written to the event stream).
    fn failures_of(
        &self,
        fails: &[(Rec, Run, Option<hydo_results::KnownFinding>)],
        rep: &HashMap<String, Res>,
        nrep: i64,
        same: &BTreeMap<i64, i64>,
    ) -> Vec<Failure> {
        let mut failures = Vec::new();
        for (f, run, known) in fails {
            let sd = f["seed"].as_i64().unwrap_or(0);
            let mut reproductions = Vec::new();
            let mut ok = true;
            // Milestone 400: a known finding is not re-run (as with `--repro 0`, nothing
            // contradicts its run); Milestone 450 (tentative number): nor is a later failure of
            // a finding whose earlier failure was run again and repeated
            let same_as = same.get(&sd).copied();
            let nrep = if known.is_some() || same_as.is_some() {
                0
            } else {
                nrep
            };
            for k in 0..nrep {
                let tag = if k == 0 {
                    format!("repro-{sd}")
                } else {
                    format!("repro{}-{sd}", k + 1)
                };
                let rr = rep.get(&tag);
                // an agent image's re-run also types the same commands (ctl=, M126); None ==
                // None otherwise
                ok = ok
                    && rr.and_then(|r| r.get("fp")) == f.get("fp")
                    && rr.and_then(|r| r.get("ctl")) == f.get("ctl");
                if let Some(r) = rr {
                    let mut rr_run = self.run_record(&tag, &run.schedule, r, role::RERUN);
                    rr_run.seed = Some(sd);
                    self.ev.write(&rr_run);
                }
                reproductions.push(repro_of(&tag, rr));
            }
            failures.push(Failure {
                signature: sig_key(&run.verdict.text),
                reproduced: ok,
                reproductions,
                timing_only: None,
                run: run.clone(),
                shrink_state: None,
                repro_command: None,
                known: known.clone(),
                same_as,
            });
        }
        failures
    }

    /// The known finding a failing first run is (Milestone 400): its finding key (the key of
    /// `hydo ci`, [`crate::findkey::of_verdict`]) in the file of `--known-findings`.
    fn known_of(&self, run: &Run) -> Option<hydo_results::KnownFinding> {
        let kf = self.known_findings.as_ref()?;
        let (_, _, key) = crate::findkey::of_verdict(&run.verdict.text, &run.findings)?;
        kf.get(&key).map(|a| hydo_results::KnownFinding {
            key,
            reason: a.reason.clone(),
        })
    }

    /// Write exploration.json, stats.json and report.md, each replaced at once (Milestone 387:
    /// the explorer writes them after the first runs and again as each shrink ends).
    fn write_reports(&self, doc: &Exploration, stats: &hydo_results::StatsDoc) {
        let _ = hydo_results::write_document(&self.out.join(hydo_results::STATS_DOC), stats);
        let _ = hydo_results::write_document(&self.out.join(hydo_results::EXPLORATION_DOC), doc);
        let p = self.out.join("report.md");
        let tmp = self.out.join("report.md.tmp");
        if std::fs::write(&tmp, md::report(doc)).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }

    /// The exploration's document and its statistics from what is done so far.
    fn assemble(
        &self,
        d: &DocIn,
        facts: &PoolFacts,
        usage: Option<crate::stats::Usage>,
        t0: Instant,
    ) -> (Exploration, hydo_results::StatsDoc) {
        let cx = self;
        let a = &cx.a;
        let seeds = d.seeds;
        let res_all = d.res_all;
        let failures = d.failures;
        let total = t0.elapsed().as_secs_f64();
        let secs: Vec<f64> = seeds
            .iter()
            .map(|sd| {
                res_all
                    .get(&format!("seed-{sd}"))
                    .and_then(|x| x.1.get("secs"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
            })
            .collect();
        let (repeats, repeats_s) = facts.repeats;
        let mut summary = Summary {
            schedules: seeds.len() as u64,
            sweep_wall_s: Some(round1(d.t_sweep)),
            runs_per_hour: Some(round1(seeds.len() as f64 / d.t_sweep.max(1e-9) * 3600.0)),
            mean_run_s: Some(round1(secs.iter().sum::<f64>() / secs.len().max(1) as f64)),
            worker_boot_s: Some(round1(facts.boot)),
            total_wall_s: Some(round1(total)),
            failures: failures.len() as u64,
            reproduced: Some(failures.iter().filter(|f| f.reproduced).count() as u64),
            known: {
                let n = failures.iter().filter(|f| f.known.is_some()).count() as u64;
                (n > 0).then_some(n)
            },
            repro_runs: (d.nrep != 1).then_some(d.nrep as u64),
            quiet_wait_s: {
                let qw = pool::quiet_waited();
                (qw > 0.0).then(|| round1(qw))
            },
            cache_hits: (facts.cache_hits > 0).then_some(facts.cache_hits as u64),
            repeats: (repeats > 0).then_some(repeats),
            repeats_saved_s: (repeats > 0).then(|| round1(repeats_s)),
            time_limit: d.time_limit.clone(),
            first_report_s: Some(round1(d.first_report_s)),
            ..Summary::default()
        };
        let nrefused = d.nrefused;
        if nrefused > 0 {
            summary.refused = Some(nrefused);
            if d.warn {
                eprintln!(
                    "hydo: warning: {nrefused} schedules did not run: the engine refused them, \
                     the host had no memory for their VM, or they ran out of host time for a \
                     reason of the engine's (ERROR host time); their run records in events.jsonl \
                     have the class refused or not-run; they are not failures"
                );
            }
        }
        // first runs that passed but may have checked nothing (results::vacuous), and (Milestone
        // 264) first runs whose page check judged no failed request (results::failures_of_unmatched)
        let mut unmatched: Vec<String> = Vec::new();
        let mut nunmatched = 0u64;
        // Milestone 355: first runs with a reaction that never fired, counted apart
        let mut unfired: Vec<String> = Vec::new();
        let mut nunfired = 0u64;
        // Milestone 368: first runs whose console the engine cut, counted apart
        let mut ncut = 0u64;
        let vacuous = seeds
            .iter()
            .filter(|sd| {
                let tag = format!("seed-{sd}");
                res_all.get(&tag).is_some_and(|x| {
                    let consoles = results::explorer_consoles(&cx.out, &tag);
                    let r = results::run_of(&tag, "", &x.1, &consoles);
                    let u = results::failures_of_unmatched(&consoles);
                    if !u.is_empty() {
                        nunmatched += 1;
                        for w in &u {
                            if !unmatched.contains(w) {
                                unmatched.push(w.clone());
                            }
                        }
                    }
                    let nf: Vec<&String> = r
                        .warnings
                        .iter()
                        .filter(|w| results::is_unfired_warning(w))
                        .collect();
                    if !nf.is_empty() {
                        nunfired += 1;
                        if unfired.is_empty() {
                            unfired.push(nf[0].clone());
                        }
                    }
                    if r.warnings
                        .iter()
                        .any(|w| results::is_console_cut_warning(w))
                    {
                        ncut += 1;
                    }
                    r.warnings.iter().any(|w| {
                        !u.contains(w)
                            && !results::is_unfired_warning(w)
                            && !results::is_console_cut_warning(w)
                    })
                })
            })
            .count() as u64;
        if nunfired > 0 {
            summary.unfired_reactions = Some(nunfired);
            if d.warn {
                eprintln!(
                    "hydo: warning: in {nunfired} of {} first runs a reaction never fired, so those runs \
                     did not test it; for example {}",
                    seeds.len(),
                    unfired.first().map(String::as_str).unwrap_or("")
                );
            }
        }
        if nunmatched > 0 && d.warn {
            eprintln!(
                "hydo: warning: in {nunmatched} of {} first runs {}",
                seeds.len(),
                unmatched.first().map(String::as_str).unwrap_or("")
            );
        }
        if ncut > 0 && d.warn {
            eprintln!(
                "hydo: warning: the engine cut the console of {ncut} of {} first runs at 64 KiB, so \
                 their checks judged only the records before the cut (the run records in events.jsonl \
                 have the warning); print less, or explore on the KVM engine",
                seeds.len()
            );
        }
        // Milestone 521: the kinds of faults: that no schedule drew for lack of --new-faults,
        // again at the end, where a person reads the outcome
        if d.warn && a.sweep.is_none() {
            if let Some(w) = cx
                .ex
                .space
                .as_ref()
                .and_then(|s| s.listed_not_drawn(&drawn(a)))
            {
                eprintln!("hydo: warning: {w}");
            }
        }
        if vacuous > 0 {
            summary.vacuous_passes = Some(vacuous);
            if d.warn {
                eprintln!(
                    "hydo: warning: {vacuous} passing first runs may have checked nothing (the workload \
                     acknowledged nothing, or a history was empty): their run records in events.jsonl \
                     have warnings"
                );
            }
        }
        let mut eshr: HashMap<String, ErrorShrink> = HashMap::new();
        for (sig, es, _) in d.edone {
            eshr.insert(sig.clone(), es.clone());
        }
        let mut error_kinds = None;
        if let Some((agg, an_runs)) = d.errors {
            summary.error_kinds_new = Some(agg.iter().filter(|x| x.new_runs > 0).count() as u64);
            summary.runs_with_new_error_kinds = Some(
                an_runs
                    .iter()
                    .filter(|x| x.2.as_ref().is_some_and(|an| !an.new.is_empty()))
                    .count() as u64,
            );
            let known = cx.known.clone().expect("loaded");
            error_kinds = Some(ErrorKinds {
                known_file: known.path.clone(),
                known_sha256: known.sha256.clone(),
                unknown: known.unknown.clone(),
                kinds: agg
                    .iter()
                    .map(|x| x.to_model(eshr.get(&x.sig).cloned()))
                    .collect(),
            });
        }
        let mut doc = cx.exploration(facts.workers, summary, d.sha.clone());
        doc.freeze_sweep = d.freeze_sweep.clone();
        doc.steer = d.steer.clone();
        doc.failures = failures
            .iter()
            .zip(&d.states)
            .map(|(f, s)| Failure {
                shrink_state: Some((*s).to_string()),
                // Milestone 387: a problem without its minimal schedule replays its failing run
                repro_command: (*s != hydo_results::shrink_state::DONE)
                    .then(|| cx.by_hand(&f.run.schedule)),
                ..f.clone()
            })
            .collect();
        doc.shrinks = d.shrunk.iter().map(|s| cx.shrink_model(s)).collect();
        doc.error_kinds = error_kinds;
        // the property table and the liveness summary over the first runs
        let merged: Vec<(String, String)> = seeds
            .iter()
            .map(|sd| {
                let tag = format!("seed-{sd}");
                let r = res_all.get(&tag).map(|x| x.1.clone()).unwrap_or_default();
                let m = merged_text(&cx.out, &tag, &r);
                (tag, m)
            })
            .collect();
        doc.properties =
            results::property_table(&merged.iter().map(|x| x.1.clone()).collect::<Vec<_>>());
        // Milestone 336: the statistics, from the first runs in seed order and the other runs
        let outcomes: Vec<Vec<String>> = merged
            .iter()
            .map(|x| crate::stats::property_outcomes(&x.1))
            .collect();
        let stats = {
            let ledger = facts.ledger.lock().expect("lock");
            let an: Vec<Option<&hydo_errors::Analysis>> = match d.errors {
                Some((_, an_runs)) => an_runs.iter().map(|x| x.2.as_ref()).collect(),
                None => Vec::new(),
            };
            let mut watched = false;
            let firsts: Vec<crate::stats::First> = seeds
                .iter()
                .enumerate()
                .map(|(i, sd)| {
                    let tag = format!("seed-{sd}");
                    let (text, r) = res_all.get(&tag).cloned().unwrap_or_default();
                    let verdict = r.get("verdict").map(py_str).unwrap_or_default();
                    let cached = r.get("cached").and_then(Value::as_bool) == Some(true);
                    let error_paths = match crate::paths::of_res(&r).filter(|p| p.watched) {
                        Some(p) => {
                            watched = true;
                            p.reached.iter().map(|x| x.place).collect()
                        }
                        None => Vec::new(),
                    };
                    let error_kinds = an
                        .get(i)
                        .copied()
                        .flatten()
                        .map(|a| {
                            let mut v: Vec<String> = a
                                .new
                                .iter()
                                .map(|k| k.sig.clone())
                                .chain(a.known.iter().map(|k| k.kind.sig.clone()))
                                .collect();
                            v.sort();
                            v.dedup();
                            v
                        })
                        .unwrap_or_default();
                    crate::stats::First {
                        seed: *sd,
                        refused: hydo_engine::not_run(&verdict),
                        fp: r.get("fp").map(py_str).unwrap_or_default(),
                        verdict,
                        cached,
                        vm_s: r.get("secs").and_then(Value::as_f64).unwrap_or(0.0),
                        job_s: (!cached).then(|| ledger.jobs.get(&tag).copied()).flatten(),
                        clock: crate::stats::clock_of(&cx.out.join("consoles"), &tag),
                        properties: outcomes.get(i).cloned().unwrap_or_default(),
                        error_kinds,
                        error_paths,
                        schedule: text,
                    }
                })
                .collect();
            let mut other: std::collections::BTreeMap<String, (u64, f64)> = Default::default();
            let mut add = |role: &str, secs: Option<f64>| {
                let e = other.entry(role.to_string()).or_insert((0, 0.0));
                e.0 += 1;
                e.1 += secs.unwrap_or(0.0);
            };
            for r in d.rep.values() {
                add(role::RERUN, r.get("secs").and_then(Value::as_f64));
            }
            for s in d.shrunk {
                for r in &s.log {
                    add("shrink", r.secs);
                }
            }
            for (_, _, log) in d.edone.iter().copied() {
                for r in log {
                    add("error-shrink", r.secs);
                }
            }
            let inp = crate::stats::Input {
                hydo_version: doc.hydo_version.clone(),
                epoch: doc.epoch,
                image: doc.image.path.clone(),
                engine: doc.engine.clone(),
                strategy: doc.config.strategy.clone(),
                seeds: doc.config.seeds.clone(),
                errlog: d.errors.is_some(),
                paths: watched,
                other_runs: other,
                wall_s: total,
                sweep_wall_s: d.t_sweep,
                clock_unit: Some(
                    if cx.arm() || cx.kvm {
                        "exits"
                    } else {
                        "hvx clock"
                    }
                    .into(),
                ),
                usage,
                guest_ram_mib: u64::try_from(cx.ram_mib).ok(),
                machine_workers: Some(hydo_engine::machine_workers(
                    cx.ram_mib.max(0) as u64 * 2 + 256,
                ) as u64),
            };
            crate::stats::build(inp, &firsts, &ledger, cx.ex.space.as_ref(), &drawn(a))
        };
        let mut with: Vec<(String, String)> = merged
            .into_iter()
            .filter(|x| x.1.contains("HYDO-ASSERT"))
            .collect();
        with.sort_by(|a, b| format!("{}.log", a.0).cmp(&format!("{}.log", b.0)));
        doc.liveness = results::liveness(&with);
        doc.paths = facts.paths.clone();
        (doc, stats)
    }
}

fn merged_text(out: &Path, tag: &str, r: &Res) -> String {
    report::merged(out, tag, r)
}

/// The image's SHA-256, computed beside the runs (an image can be gigabytes).
type ShaThread = Option<std::thread::JoinHandle<Option<String>>>;

fn join_sha(sha: ShaThread) -> Option<String> {
    sha.and_then(|h| h.join().ok()).flatten()
}

impl Cx {
    fn run_record(&self, tag: &str, text: &str, r: &Res, role: &str) -> Run {
        let run = results::explorer_run(&self.out, tag, text, r, role);
        self.ev.counted(&run);
        run
    }

    fn image_file(&self) -> PathBuf {
        if self.arm() {
            self.hvm_image()
        } else {
            self.build.join(&self.image)
        }
    }

    fn image_sha_thread(&self) -> ShaThread {
        let p = self.image_file();
        Some(std::thread::spawn(move || {
            hydo_engine::image::sha256_file_once(&p).ok()
        }))
    }

    fn mode(&self) -> &'static str {
        if self.a.schedule.is_some() {
            "schedule"
        } else if self.a.sweep.is_some() {
            "sweep"
        } else {
            "seeds"
        }
    }

    fn config(&self) -> Config {
        let a = &self.a;
        let mode = self.mode();
        Config {
            strategy: a
                .sweep
                .as_ref()
                .map(|s| format!("sweep:{s}"))
                .unwrap_or_else(|| a.strategy.clone()),
            seeds: (mode == "seeds").then(|| a.seeds.clone()),
            sweep: a.sweep.clone(),
            branch_marker: None,
            variants: None,
            schedule: a.schedule.clone(),
            argv: self.argv.clone(),
            shard: a.shard.clone(),
        }
    }

    fn engine_info(&self, workers: usize) -> hydo_results::Engine {
        let hvm_b = self.arm();
        let guest_kernel = if hvm_b {
            hvm::image_kernel(&self.hvm_image()).map(|(_, sha)| {
                let k = self
                    .hvm_kernel
                    .clone()
                    .unwrap_or_else(|| self.hvm_default_kernel());
                format!(
                    "{} (sha256 {})",
                    k.file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    head(&sha, 16)
                )
            })
        } else {
            None
        };
        let hvx_dev = (!hvm_b && !self.kvm).then(|| hvx::device_of(&self.env.config.engine));
        hydo_results::Engine {
            backend: Some(
                if hvm_b {
                    "hvm"
                } else if self.kvm {
                    "kvm"
                } else {
                    "hvx"
                }
                .into(),
            ),
            args: Some(self.engine_args()),
            ram_mib: Some(self.ram_mib as u64),
            vcpus: Some(self.vcpus as u64),
            cpu: Some(self.cpu.clone()),
            guest_kernel,
            // Milestone 494 (tentative number): the configured device and its module
            module_srcversion: hvx_dev.as_ref().and_then(|d| d.srcversion.clone()),
            // a side module's device only: an exploration on /dev/hvx records what it did before
            device: hvx_dev.filter(|d| !d.is_default()).map(|d| d.path),
            workers: Some(workers as u64),
            host_cpu: hydo_results::HostCpu::of(hydo_engine::host_cpu()),
        }
    }

    fn image_info(&self, sha: Option<String>) -> Image {
        crate::results::image_of(&self.image, &self.image_file(), sha)
    }

    fn start_record(&self, workers: usize) -> Start {
        Start {
            hydo_version: Some(env!("CARGO_PKG_VERSION").into()),
            epoch: crate::results::this_epoch(),
            mode: self.mode().into(),
            config: self.config(),
            image: self.image_info(None),
            engine: self.engine_info(workers),
            ..Start::default()
        }
    }

    fn exploration(&self, workers: usize, summary: Summary, sha: Option<String>) -> Exploration {
        Exploration {
            hydo_version: Some(env!("CARGO_PKG_VERSION").into()),
            epoch: crate::results::this_epoch(),
            mode: self.mode().into(),
            config: self.config(),
            image: self.image_info(sha),
            engine: self.engine_info(workers),
            summary,
            artifacts: ExplorationArtifacts {
                events: hydo_results::EVENTS.into(),
                report: (self.mode() != "schedule").then(|| "report.md".into()),
                consoles: Some("consoles".into()),
            },
            ..Exploration::default()
        }
    }

    fn shrink_model(&self, s: &Shrunk) -> hydo_results::Shrink {
        let r = &s.rec;
        let st = |k: &str| r.get(k).filter(|v| !v.is_null()).map(py_str);
        let minimal = py_str(&r["minimal"]);
        let confirmations: Vec<Reproduction> =
            s.conf.iter().map(|(t, x)| repro_of(t, Some(x))).collect();
        hydo_results::Shrink {
            class: s.key.0.clone(),
            signature: s.key.1.clone(),
            from_seed: r["from_seed"].as_i64().unwrap_or(0),
            verdict: py_str(&r["verdict"]),
            tries: r["tries"].as_u64().unwrap_or(0),
            min_class: st("min_class"),
            min_verdict: st("min_verdict"),
            identical: s.conf[0].1.get("fp") == s.conf[1].1.get("fp"),
            confirmations,
            repro_command: Some(self.by_hand(&minimal)),
            composition: st("composition"),
            commands: r
                .get("commands")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(py_str).collect()),
            contents: r.get("contents").and_then(Value::as_object).cloned(),
            stable: st("stable"),
            stable_schedule: st("stable_schedule"),
            stable_note: st("stable_note"),
            fault_kinds: st("fault_kinds"),
            minimal,
            ..hydo_results::Shrink::default()
        }
    }
}

#[cfg(test)]
mod tests {
    /// Milestone 500 (tentative number): the busy threads are the smaller of the load average and
    /// the threads busy now, so a build that ended does not hold back the pool.
    #[test]
    fn the_busy_threads_are_the_smaller_measure() {
        use super::{busy_of, cpu_times};
        assert_eq!(busy_of(Some(4.21), Some(0.2)), 0, "a build that just ended");
        assert_eq!(busy_of(Some(3.0), Some(2.9)), 3, "another session's VMs");
        assert_eq!(busy_of(Some(0.4), Some(3.6)), 0, "a moment's peak");
        assert_eq!(
            busy_of(Some(2.6), None),
            3,
            "no /proc/stat: the load average"
        );
        assert_eq!(busy_of(None, Some(1.6)), 2);
        assert_eq!(busy_of(None, None), 0);
        let stat = "cpu  100 5 50 800 20 3 2 10 7 0\ncpu0 50 2 25 400 10 1 1 5 3 0\n\
                    cpu1 50 3 25 400 10 2 1 5 4 0\nintr 1 2 3\nctxt 99\n";
        // total: the first 8 columns (guest time is inside user); busy: all but idle and iowait
        assert_eq!(cpu_times(stat), Some((170, 990, 2)));
        assert_eq!(cpu_times("intr 1\n"), None);
        assert_eq!(cpu_times("cpu  1 2\n"), None);
    }

    /// Milestone 508 (tentative number): the hvx pool keeps one more VM and 1 GiB free beside its
    /// workers' estimates.
    #[test]
    fn the_hvx_pool_keeps_room_for_one_more_vm() {
        use super::hvx_workers;
        // the four-service stack: 1,024 MiB RAM, a 2,305 MiB image, 6,657 MiB per worker
        assert_eq!(hvx_workers(8, Some(30440), 6657, 3329), 3);
        // the voting app and the release's Redis keep their counts
        assert_eq!(hvx_workers(8, Some(30440), 11649, 4737), 2);
        assert_eq!(hvx_workers(8, Some(30440), 3585, 1153), 7);
        assert_eq!(hvx_workers(8, Some(2000), 3585, 1153), 1);
        assert_eq!(hvx_workers(6, None, 3585, 1153), 6);
    }

    /// Milestone 516 (tentative number): an hvx pool makes one VM ahead between its workers when
    /// that gives it more workers, and the word names a lock file in the output folder.
    #[test]
    fn an_hvx_pool_makes_one_vm_ahead_when_that_gives_more_workers() {
        use super::{hvx_ahead_word, hvx_plan, HvxPlan};
        let plan =
            |free, ram, img, data, asked| hvx_plan(free, Some(30300), ram, img, data, asked, false);
        // the four-service stack (1,024 MiB of RAM, a 2,305 MiB image, a 512 MiB data
        // partition): 3 workers with a VM ahead each, 4 with one between them
        let stack = plan(8, 1024, 2305, 512, None);
        assert_eq!(
            stack,
            HvxPlan {
                machine: 4,
                machine_one_ahead: true,
                one_ahead: true,
                reuse: false
            }
        );
        // the voting app (2,048 MiB, 2,689 MiB, 1,280 MiB): 2 workers either way, each with its
        // own VM ahead
        let voting = plan(8, 2048, 2689, 1280, None);
        assert_eq!((voting.machine, voting.one_ahead), (2, false));
        // the release's Redis (1,024 MiB, 129 MiB, 64 MiB): the threads decide
        assert!(!plan(6, 1024, 129, 64, None).one_ahead);
        assert_eq!(plan(8, 1024, 129, 64, None).machine, 8);
        // --workers N: one VM between them only for more workers than each can have one for
        assert!(!plan(8, 1024, 2305, 512, Some(3)).one_ahead);
        assert!(plan(8, 1024, 2305, 512, Some(4)).one_ahead);
        assert!(!plan(8, 1024, 2305, 512, Some(1)).one_ahead);
        // unknown memory: the threads decide, each worker with its own VM ahead
        assert_eq!(
            hvx_plan(4, None, 1024, 2305, 512, None, false),
            HvxPlan {
                machine: 4,
                machine_one_ahead: false,
                one_ahead: false,
                reuse: false
            }
        );
        let dir = std::env::temp_dir().join(format!("hydo-ahead-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock = dir.join(".vm-ahead.lock");
        assert_eq!(
            hvx_ahead_word(&dir),
            format!("HYDO_HVX_PREPARE_LOCK={}", lock.display())
        );
        assert!(lock.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 525 (tentative number): engines that reset their VMs in place hold one VM each
    /// and make none ahead, so the pool counts one VM per worker and one more kept free; the
    /// memory gate adds workers later.
    #[test]
    fn an_hvx_pool_that_reuses_its_vms_counts_one_vm_per_worker() {
        use super::{hvx_plan, hvx_reuses, HvxPlan};
        let plan = |free, ram, img, data| hvx_plan(free, Some(30300), ram, img, data, None, true);
        // the voting app: (30,300 - 4,737 - 1,024) / (4,737 + 256 + 3,328) = 2.9
        assert_eq!(
            plan(8, 2048, 2689, 1280),
            HvxPlan {
                machine: 2,
                machine_one_ahead: false,
                one_ahead: false,
                reuse: true
            }
        );
        // the four-service stack: (30,300 - 3,329 - 1,024) / (3,329 + 256 + 1,536) = 5.1
        assert_eq!(plan(8, 1024, 2305, 512).machine, 5);
        assert_eq!(plan(4, 1024, 2305, 512).machine, 4);
        // the release's Redis: the threads decide
        assert_eq!(plan(8, 1024, 129, 64).machine, 8);
        // --workers N never makes one VM ahead between them
        assert!(!hvx_plan(8, Some(30300), 1024, 2305, 512, Some(4), true).one_ahead);
        assert_eq!(hvx_plan(3, None, 2048, 2689, 1280, None, true).machine, 3);
        let env = |p: &[(&str, &str)]| hydo_config::Env::from_pairs(p.iter().copied());
        assert!(hvx_reuses(&env(&[]), 1));
        assert!(hvx_reuses(&env(&[("HYDO_HVX_REUSE", "1")]), 1));
        assert!(!hvx_reuses(&env(&[("HYDO_HVX_REUSE", "0")]), 1));
        assert!(!hvx_reuses(&env(&[]), 2), "several vCPUs: no reuse");
        assert!(!hvx_reuses(&env(&[("HVX_PT_TRACE_VM", "1")]), 1));
        assert!(!hvx_reuses(&env(&[("HVX_EXPLORE_PT_ELF", "/x")]), 1));
    }

    /// Milestone 508 (tentative number): with --workers the pool names what the machine would give.
    #[test]
    fn the_machine_line_names_threads_and_memory() {
        use super::{machine_line, Threads};
        let t = Threads { hw: 8, busy: 2 };
        assert_eq!(t.free(), 6);
        assert_eq!(Threads { hw: 4, busy: 7 }.free(), 1);
        let copies = hydo_engine::WorkerMemory::copies(2048);
        assert_eq!(
            machine_line(t, 2, Some(9000), copies, 0, 0),
            "pool: without --workers this machine would have 2 workers: 6 of 8 hardware threads \
             are free (2 busy), and 9000 MiB available hold 2 workers of 4352 MiB each"
        );
        let shared = hydo_engine::WorkerMemory {
            shared: 1024,
            per_worker: 1280,
        };
        assert_eq!(
            machine_line(Threads { hw: 8, busy: 0 }, 1, Some(2000), shared, 0, 3),
            "pool: without --workers this machine would have 1 worker, and up to 3 more when the \
             memory of the first allows: 8 of 8 hardware threads are free (0 busy), and 2000 MiB \
             available hold 0 workers of 1280 MiB each beside 1024 MiB that they share"
        );
        assert!(machine_line(t, 6, None, copies, 0, 0).ends_with("the available memory is unknown"));
        assert!(machine_line(t, 3, Some(30440), copies, 4353, 0).ends_with(
            "30440 MiB available hold 5 workers of 4352 MiB each beside 4353 MiB kept free"
        ));
    }

    /// Milestone 504 (tentative number): the Mac's processors' ticks, and a real sample on a Mac.
    #[test]
    fn the_macs_ticks_count_busy_and_total() {
        use super::mac_times;
        // two processors: user, system, idle, nice
        assert_eq!(
            mac_times(&[[100, 50, 800, 5], [40, 10, 900, 0]]),
            (205, 1905, 2)
        );
        assert_eq!(mac_times(&[]), (0, 0, 1));
        #[cfg(target_os = "macos")]
        {
            let t = super::mac_ticks().expect("host_processor_info");
            assert_eq!(
                t.len(),
                std::thread::available_parallelism().map_or(0, |n| n.get())
            );
            let b = super::busy_now(std::time::Duration::from_millis(100)).expect("a sample");
            assert!((0.0..=t.len() as f64 + 0.01).contains(&b), "{b}");
        }
    }

    /// Milestone 460 (tentative number): the result cache keys a KVM run of the host's form by the
    /// CPU's vendor and model, and a run with portable fingerprints by that form, so that a result
    /// cached on an AMD host stands for an Intel host's run and back.
    #[test]
    fn the_cache_keys_portable_kvm_runs_by_their_form_not_the_cpu() {
        use super::{cache_engine_key, cache_host_key};
        let amd = || {
            Some((
                "AuthenticAMD".to_string(),
                "AMD EPYC 9V74 80-Core Processor".to_string(),
            ))
        };
        let intel = || {
            Some((
                "GenuineIntel".to_string(),
                "Intel(R) Xeon(R) 6975P-C".to_string(),
            ))
        };
        assert_ne!(cache_host_key(amd(), false), cache_host_key(intel(), false));
        assert_eq!(
            cache_host_key(amd(), false),
            "cpu=AuthenticAMD AMD EPYC 9V74 80-Core Processor"
        );
        assert_eq!(cache_host_key(None, false), "cpu=?");
        assert_eq!(cache_host_key(amd(), true), cache_host_key(intel(), true));
        assert_eq!(cache_host_key(None, true), "cpu=portable");
        // the two forms never share an entry: the key holds the engine arguments too
        let args: Vec<String> = hydo_engine::kvm::PORTABLE_FP.map(String::from).to_vec();
        let a = cache_engine_key("kvm", "p", &cache_host_key(amd(), true), &args);
        let b = cache_engine_key("kvm", "p", &cache_host_key(intel(), true), &args);
        assert_eq!(a, b);
        assert_ne!(
            a,
            cache_engine_key("kvm", "p", &cache_host_key(amd(), false), &[])
        );
    }

    use super::*;
    use crate::steer::{Goal, Source};

    fn args(extra: &[&str]) -> Args {
        let mut v: Vec<String> = ["--image", "i.img", "--out", "o"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        v.extend(extra.iter().map(|s| s.to_string()));
        args::parse(&v).unwrap()
    }

    /// `--steer <id>`: the manifest's entry of that id (its pattern and goal), else the SDK's
    /// records; `--steer-match`: a pattern; `--steer-goal` overrides the entry's goal (M209).
    #[test]
    fn the_steered_value_comes_from_the_entry_the_sdk_or_the_pattern() {
        let m = json!({"steer": [{"id": "queue_len", "match": "length: (\\d+)", "goal": "max"}]});
        let Some((Source::Pattern { id, re }, g)) =
            steer_source(&args(&["--steer", "queue_len"]), Some(&m)).unwrap()
        else {
            panic!("the entry")
        };
        assert_eq!(
            (id.as_str(), re.as_str(), g),
            ("queue_len", "length: (\\d+)", Some(Goal::Max))
        );
        let a = args(&["--steer", "queue_len", "--steer-goal", "min"]);
        let Some((_, g)) = steer_source(&a, Some(&m)).unwrap() else {
            panic!("the entry")
        };
        assert_eq!(g, Some(Goal::Min));
        let Some((Source::Sdk { id }, None)) =
            steer_source(&args(&["--steer", "other"]), Some(&m)).unwrap()
        else {
            panic!("the SDK's records")
        };
        assert_eq!(id, "other");
        assert!(matches!(
            steer_source(&args(&["--steer-match", "x=(\\d+)"]), None).unwrap(),
            Some((Source::Pattern { .. }, None))
        ));
        assert!(steer_source(&args(&["--steer-match", "("]), None).is_err());
        assert!(steer_source(&args(&["--steer", "q", "--sweep", "kill"]), None).is_err());
        assert!(steer_source(&args(&[]), None).unwrap().is_none());
        let both = [
            "--image",
            "i",
            "--out",
            "o",
            "--steer",
            "a",
            "--steer-match",
            "b",
        ];
        assert!(args::parse(&both.map(String::from)).is_err());
    }
}
