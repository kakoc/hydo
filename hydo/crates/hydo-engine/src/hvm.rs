//! The hvm engine (Apple Silicon, Hypervisor.framework): the Rust engine `hydo-hvm`
//! (`hydo/crates/hydo-hvm`, M143, the port of the C `hvmx`, which was deleted in M147), as a
//! program; `HYDO_HVM=inproc` runs it on a thread of this process ([`crate::hvm_inproc`]; one VM
//! per process, and this process must carry the hypervisor entitlement). See [`program`].
//!
//! The command line, as the Mac CLI builds it:
//!
//! ```text
//! [env HVM_DISK=<data disk>] hydo-hvm [--ram-mib N] [--image-epoch N] --control boot serve|one <Image> <initramfs> <outdir> ["<schedule>"]
//! ```
//!
//! `--image-epoch` names the fingerprint epoch of an image built before this hydo's (Milestone
//! 290: such an image's fingerprints hash its disk byte by byte, as before).
//!
//! The plain `one` and `serve` modes, `--control one` and the request RUN were the shell-init
//! images' and were deleted in Milestone 145.
//!
//! The data disk is `<image without .cpio.gz>-disk.img` next to the initramfs, attached only when
//! it exists. An image built for the second guest kernel names it in `/etc/hydo/kernel`
//! (`<file name> <sha256>`); [`kernel_for`] resolves and checks it.
//!
//! Since M119 hvmx speaks hvx_explore's lock-step protocol ([`crate::lockstep`]): `CTL`/`RESUME`
//! through [`crate::ControlledWorker::lockstep`] on a serve worker. The clock is the exit count
//! instead of hvx's icount.

use crate::image::{embedded_file, sha256_file, ImageError};
use crate::process::{ControlledBoot, ControlledRun};
use crate::{BootSpec, ControlledEngine, EngineError, EngineKind};
use hydo_schedule::Schedule;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How to start hvmx.
#[derive(Clone, Debug)]
pub struct Hvm {
    /// The engine program ([`program`]: `hydo-hvm`), signed with
    /// the hypervisor entitlement (a `hydo-hvm` that is not gets signed before it runs).
    pub hvmx: PathBuf,
    /// Environment for the engine process (on top of this process's); an engine in this process
    /// reads the configuration variables among them on top of `config`.
    pub env: Vec<(String, String)>,
    /// The configuration the program read at its start (`hydo_config::Env::process`, M144):
    /// where the engine runs and, for an engine in this process, its options.
    pub config: hydo_config::Env,
}

impl Hvm {
    /// The release (and repository) layout: the engine [`program`] of `root`.
    pub fn for_release(root: &Path, config: hydo_config::Env) -> Hvm {
        Hvm {
            hvmx: program(root, &hydo_config::hvm::Engine::from_env(&config)),
            env: Vec::new(),
            config,
        }
    }

    /// The configuration an engine in this process sees: `config`, then `env` on top.
    pub(crate) fn engine_env(&self) -> hydo_config::Env {
        self.config
            .with(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    }

    /// Whether the engine runs in this process (`HYDO_HVM=inproc`).
    pub fn in_process(&self) -> bool {
        hydo_config::hvm::Engine::from_env(&self.engine_env()).choice
            == hydo_config::hvm::Choice::InProcess
    }

    fn argv(&self, spec: &BootSpec, mode: &str) -> Vec<String> {
        let mut a = vec![self.hvmx.display().to_string()];
        a.extend(spec.engine_args(EngineKind::Hvm));
        a.push(mode.into());
        a.push(spec.kernel.display().to_string());
        a.push(spec.image.display().to_string());
        a.push(spec.outdir.display().to_string());
        a
    }

    fn command(&self, spec: &BootSpec, argv: &[String]) -> Command {
        let mut c = Command::new(&argv[0]);
        c.args(&argv[1..]);
        for (k, v) in &self.env {
            c.env(k, v);
        }
        if let Some(d) = disk_for(&spec.image) {
            c.env(hydo_config::registry::HVM_DISK, d);
        }
        if let Some(p) = contracts_for(&spec.image) {
            c.env(hydo_config::registry::HYDO_CONTRACTS, p);
        }
        // Milestone 263: the image's added disks (guest.disks)
        if let Some(d) = crate::image::guest_disks(&spec.image) {
            c.env(hydo_config::registry::HYDO_GUEST_DISKS, d);
        }
        // Milestone 481 (tentative number): seeded reads of the guest's counter
        // (guest.clock_jitter)
        if crate::image::clock_jitter(&spec.image) {
            c.env(hydo_config::registry::HYDO_CLOCK_JITTER, "1");
        }
        c
    }

    fn check_built(&self) -> Result<(), EngineError> {
        if !crate::hvx::is_executable(&self.hvmx) {
            return Err(EngineError::NotBuilt(self.hvmx.clone()));
        }
        if self.hvmx.file_name().is_some_and(|n| n == "hydo-hvm") {
            ensure_signed(&self.hvmx).map_err(EngineError::Io)?;
        }
        Ok(())
    }

    /// argv for a controlled mode: `flags` go in front of the mode, `last` after the paths.
    fn control_argv(
        &self,
        spec: &BootSpec,
        mode: &str,
        flags: &[&str],
        last: Option<&Schedule>,
    ) -> Vec<String> {
        let mut argv = self.argv(spec, mode);
        let at = argv.len() - 4; // ... <mode> <Image> <initramfs> <outdir>
        for (i, f) in flags.iter().enumerate() {
            argv.insert(at + i, f.to_string());
        }
        if let Some(s) = last {
            argv.push(s.to_string());
        }
        argv
    }
}

/// The Mac engine program of a tree or a release at `root`: `$HYDO_HVM_ENGINE` when set; else a
/// tree's `target/release/hydo-hvm` or a release's `bin/hydo-hvm`, the first that is executable;
/// else the release's path (which then does not exist, and whoever runs it says so).
pub fn program(root: &Path, e: &hydo_config::hvm::Engine) -> PathBuf {
    if let Some(p) = &e.program {
        return p.clone();
    }
    let tree = root.join("target").join("release").join("hydo-hvm");
    let release = root.join("bin").join("hydo-hvm");
    if crate::hvx::is_executable(&tree) {
        return tree;
    }
    release
}

/// The hypervisor entitlement (`hv/hvm/hv.entitlements`).
pub const ENTITLEMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.hypervisor</key><true/></dict></plist>
"#;

/// Sign `prog` ad hoc with the hypervisor entitlement unless it already has it (cargo builds the
/// program unsigned; Hypervisor.framework refuses a process without it). Checked once per file
/// version in this process.
pub fn ensure_signed(prog: &Path) -> std::io::Result<()> {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static DONE: Mutex<Option<HashSet<(PathBuf, std::time::SystemTime)>>> = Mutex::new(None);
    let mtime = std::fs::metadata(prog)?.modified()?;
    let key = (prog.to_path_buf(), mtime);
    let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
    if done.get_or_insert_with(HashSet::new).contains(&key) {
        return Ok(());
    }
    let has = Command::new("codesign")
        .args(["-d", "--entitlements", "-"])
        .arg(prog)
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout).contains("com.apple.security.hypervisor")
                || String::from_utf8_lossy(&o.stderr).contains("com.apple.security.hypervisor")
        })
        .unwrap_or(false);
    if !has {
        let plist =
            std::env::temp_dir().join(format!("hydo-hv-{}.entitlements", std::process::id()));
        std::fs::write(&plist, ENTITLEMENTS)?;
        let st = Command::new("codesign")
            .args(["--force", "--entitlements"])
            .arg(&plist)
            .args(["-s", "-"])
            .arg(prog)
            .output();
        let _ = std::fs::remove_file(&plist);
        let st = st?;
        if !st.status.success() {
            return Err(std::io::Error::other(format!(
                "codesign {}: {}",
                prog.display(),
                String::from_utf8_lossy(&st.stderr).trim()
            )));
        }
    }
    let mtime = std::fs::metadata(prog)?.modified()?;
    done.get_or_insert_with(HashSet::new)
        .insert((prog.to_path_buf(), mtime));
    Ok(())
}

/// The data disk built next to an arm64 initramfs (`X-arm64.cpio.gz` -> `X-arm64-disk.img`), if it exists.
/// The function contracts' plan next to an image (`<image>.contracts.json`, Milestone 241),
/// when `hydo build` wrote one: the engine then stops at the contracted functions.
pub fn contracts_for(image: &Path) -> Option<PathBuf> {
    let p = hydo_contracts::plan::plan_path(image);
    p.exists().then_some(p)
}

pub fn disk_for(image: &Path) -> Option<PathBuf> {
    let s = image.to_str()?;
    let d = PathBuf::from(format!("{}-disk.img", s.strip_suffix(".cpio.gz")?));
    d.exists().then_some(d)
}

/// (file name, sha256) of the kernel an image was built for (`/etc/hydo/kernel`), or None.
pub fn image_kernel(image: &Path) -> Option<(String, String)> {
    let text = embedded_file(image, "etc/hydo/kernel").ok()?;
    let mut w = text.split_whitespace();
    Some((w.next()?.to_string(), w.next()?.to_string()))
}

/// The kernel file to boot `image` with (hvm_backend.kernel_for): `kernel` when given, else the
/// image's recorded kernel next to `default`, else `default`. A recorded kernel is checked by
/// sha256, so a run never boots a kernel the image was not built for. Err: the message
/// hvm_backend raises (SystemExit text).
pub fn kernel_for(image: &Path, kernel: Option<&Path>, default: &Path) -> Result<PathBuf, String> {
    let Some((name, sha)) = image_kernel(image) else {
        return Ok(kernel.unwrap_or(default).to_path_buf());
    };
    let path = match kernel {
        Some(k) => k.to_path_buf(),
        None => default.parent().unwrap_or(Path::new("")).join(&name),
    };
    let short = &sha[..sha.len().min(16)];
    if !path.is_file() {
        return Err(format!(
            "{} was built for the guest kernel {} (sha256 {}...) and it is not at {} \
             (hv/hvm/explore/build-guest-netns.sh builds it)",
            image.display(),
            name,
            short,
            path.display()
        ));
    }
    let got = sha256_file(&path).map_err(|e| e.to_string())?;
    if got != sha {
        return Err(format!(
            "{} was built for the guest kernel {} (sha256 {}...), but {} has sha256 {}...",
            image.display(),
            name,
            short,
            path.display(),
            &got[..16]
        ));
    }
    Ok(path)
}

/// True when the image's compiled manifest names a tc binary (hvm_backend.image_has_tc).
pub fn image_has_tc(image: &Path) -> Result<bool, ImageError> {
    let text = embedded_file(image, "etc/hydo/manifest.sh")?;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("HYDO_TC=") {
            return Ok(!v.trim_matches(|c| c == '\'' || c == '"').is_empty());
        }
    }
    Ok(false)
}

impl Hvm {
    /// Whether the engine's snapshots are RAM bases that its workers share (`HVM_RAM_SHARE`,
    /// on unless `0`; Milestone 335).
    pub fn shares_ram(&self) -> bool {
        !hydo_config::hvm::Options::from_env(&self.engine_env()).no_ram_share
    }
}

/// What the Mac engine's workers of a guest of `ram_mib` need (Milestone 335,
/// docs/design/mac-cow.md "What a worker costs"). With RAM bases the workers share S0's and S1's
/// bases: the guest's pages that are not zero, measured at 6 % (Redis, 1 GiB) to 26 % (Meilisearch,
/// 2 GiB) of its RAM each, counted here as half of the RAM for both. A worker holds the pages its
/// runs write and its own heap: at most 132 MiB on Redis and 1,172 MiB on Meilisearch, whose
/// runs write half of its RAM, counted as half of the RAM and 256 MiB. Without, a worker holds its
/// guest RAM and its snapshots' copies.
pub fn worker_memory(ram_mib: u64, shared: bool) -> crate::WorkerMemory {
    if shared {
        crate::WorkerMemory {
            shared: ram_mib / 2,
            per_worker: ram_mib / 2 + 256,
        }
    } else {
        crate::WorkerMemory::copies(ram_mib)
    }
}

impl ControlledEngine for Hvm {
    fn kind(&self) -> EngineKind {
        EngineKind::Hvm
    }

    fn worker_memory(&self, spec: &BootSpec) -> crate::WorkerMemory {
        worker_memory(spec.ram_mib as u64, self.shares_ram())
    }

    fn start_controlled(
        &self,
        spec: &BootSpec,
        boot: &Schedule,
        stderr_log: &Path,
    ) -> Result<ControlledBoot, EngineError> {
        no_branch_tick(spec)?;
        if self.in_process() {
            return crate::hvm_inproc::start_controlled(self, spec, boot, stderr_log);
        }
        self.check_built()?;
        let argv = self.control_argv(spec, "serve", &["--control", "boot"], Some(boot));
        ControlledBoot::start(self.command(spec, &argv), stderr_log)
    }

    fn one_controlled(
        &self,
        spec: &BootSpec,
        schedule: &Schedule,
        stderr_log: &Path,
    ) -> Result<ControlledRun, EngineError> {
        no_branch_tick(spec)?;
        if self.in_process() {
            return crate::hvm_inproc::one_controlled(self, spec, schedule, stderr_log);
        }
        self.check_built()?;
        let argv = self.control_argv(spec, "one", &["--control", "boot"], Some(schedule));
        ControlledRun::start(self.command(spec, &argv), stderr_log)
    }
}

/// Milestone 274: the Mac engine has no counter of the guest's branches (hv/hvm/PROBE.md: the
/// guest PMU traps with nothing behind it on an M2, and the host's counters count the host too),
/// so an image with the branch tick (`guest.branch_tick`) is refused before any VM
/// (docs/design/exit-free-loops.md).
fn no_branch_tick(spec: &BootSpec) -> Result<(), EngineError> {
    match crate::image::branch_tick(&spec.image) {
        None => Ok(()),
        Some(_) => Err(EngineError::Unsupported(
            "guest.branch_tick needs a counter of the guest's branches, which the Mac engine \
             does not have: run this image on the KVM engine of an Intel host \
             (docs/design/exit-free-loops.md)"
                .into(),
        )),
    }
}
