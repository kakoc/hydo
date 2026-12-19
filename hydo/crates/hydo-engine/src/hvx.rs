//! The hvx engine (x86_64 Linux, VT-x, `/dev/hvx`): the Rust engine `hydo-hvx` (M132; the C
//! `hvx_explore` it replaced was deleted in M137), run in this process or as a program.
//!
//! Where it runs ([`Hvx::in_process`]): on a thread of this process ([`crate::inproc`]) when this
//! process can open the device (root, or a user in the udev rule's group), otherwise as the
//! program `hydo-hvx` under the shared-lock wrapper with sudo. `HYDO_ENGINE=inproc` or
//! `HYDO_ENGINE=process` forces one of the two; `HYDO_SUDO=1` keeps the program with sudo (the
//! group `hydo_config::engine::Engine`, read from [`Hvx::config`] with the overrides). The
//! values, the transcript lines and every result are the same either way (M142: in this process the
//! calls are Rust values over channels, [`crate::link::ChanLink`]; to the program they are its lines).
//!
//! The program's command lines (the same as the C engine's had):
//!
//! ```text
//! <hvx-run> sudo env [<extra env>...] <hydo-hvx> [--ram-mib N] [--vcpus N] [--cpu v3]
//!     --control boot serve <bzImage> <initramfs> <image> <outdir> ["<boot schedule>"]
//!                                                  (then CTL/RESUME/QUIT on stdin; M121)
//!     --control boot one   <bzImage> <initramfs> <image> <outdir> "<schedule>"
//! ```
//!
//! The plain `one` and `serve` modes, `--control one` and the requests RUN and BRANCH were the
//! shell-init images' and were deleted in Milestone 145.
//!
//! `hvx-run` takes the shared module lock (`flock -s $HYDO_LOCK`) and drops the `sudo` when the
//! user can open the device; without a wrapper the program is started directly. In this process
//! the engine thread takes the same shared lock itself ([`crate::inproc`]).

use crate::process::{ControlledBoot, ControlledRun};
use crate::{BootSpec, ControlledEngine, EngineError, EngineKind};
use hydo_schedule::Schedule;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use hydo_hvx::device::Device;

/// The device a configuration names (`HVX_DEV`, default `/dev/hvx`) and the module behind it on
/// this host (Milestone 494, tentative number): what a record names instead of the main module.
pub fn device_of(e: &hydo_config::engine::Engine) -> Device {
    Device::of_path(e.dev())
}

/// How to start the hvx engine.
#[derive(Clone, Debug)]
pub struct Hvx {
    /// The engine program (`hydo-hvx`; see [`program`]), used when the engine does not run in
    /// this process.
    pub engine: PathBuf,
    /// The shared-lock wrapper (`libexec/hvx-run`, or the bare-metal machine's `~/bin/hvx-run`); None: run the
    /// engine directly (as root, or as a user who can open the device).
    pub hvx_run: Option<PathBuf>,
    /// Extra `KEY=VALUE` words put after `sudo env` (explore.py's EXTRA_ENV); an engine in this
    /// process reads them on top of `env`.
    pub extra_env: Vec<String>,
    /// Environment for the wrapper process itself (HYDO_LOCK, HVX_DEV, PATH ...); an engine in
    /// this process reads the configuration variables among them on top of `config`.
    pub env: Vec<(String, String)>,
    /// The configuration the program read at its start (`hydo_config::Env::process`, M144):
    /// where the engine runs and, for an engine in this process, its options.
    pub config: hydo_config::Env,
}

impl Hvx {
    /// The release layout: `<root>/bin/hydo-hvx` and `<root>/libexec/hvx-run`.
    pub fn for_release(root: &Path, config: hydo_config::Env) -> Hvx {
        Hvx {
            engine: root.join("bin").join("hydo-hvx"),
            hvx_run: Some(root.join("libexec").join("hvx-run")),
            extra_env: Vec::new(),
            env: Vec::new(),
            config,
        }
    }

    /// The argv for `mode` (one or serve), without the control flags and the schedule.
    fn argv(&self, spec: &BootSpec, mode: &str) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        if let Some(w) = &self.hvx_run {
            a.push(w.display().to_string());
            a.push("sudo".into());
            a.push("env".into());
            a.extend(self.extra_env.iter().cloned());
            a.extend(self.device_word());
        }
        a.push(self.engine.display().to_string());
        a.extend(spec.engine_args(EngineKind::Hvx));
        a.push(mode.into());
        a.push(spec.kernel.display().to_string());
        a.push(
            spec.initrd
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        );
        a.push(spec.image.display().to_string());
        a.push(spec.outdir.display().to_string());
        a
    }

    fn command(&self, argv: &[String]) -> Command {
        let mut c = Command::new(&argv[0]);
        c.args(&argv[1..]);
        for (k, v) in &self.env {
            c.env(k, v);
        }
        c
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
        let at = argv.len() - 5; // ... <mode> <kernel> <initrd> <image> <outdir>
        for (i, f) in flags.iter().enumerate() {
            argv.insert(at + i, f.to_string());
        }
        if let Some(s) = last {
            argv.push(s.to_string());
        }
        argv
    }

    /// The device among the words after `sudo env` (Milestone 494, tentative number): `sudo`
    /// resets the environment, so a configured `HVX_DEV` reaches the engine program only as a
    /// word. Before, a wrapper that did not pass it on (the bare-metal machine's `~/bin/hvx-run`)
    /// left the engine on the main module `/dev/hvx`. None when no device is configured or the
    /// extra words name one already.
    fn device_word(&self) -> Option<String> {
        use hydo_config::registry::HVX_DEV;
        let prefix = format!("{HVX_DEV}=");
        if self.extra_env.iter().any(|w| w.starts_with(&prefix)) {
            return None;
        }
        crate::inproc::settings(self)
            .nonempty(HVX_DEV)
            .map(|d| format!("{prefix}{d}"))
    }

    /// The device the engine opens: the configured `HVX_DEV`, else `/dev/hvx`.
    pub fn device(&self) -> String {
        crate::inproc::settings(self)
            .nonempty(hydo_config::registry::HVX_DEV)
            .unwrap_or_else(|| hydo_hvx::device::DEFAULT_DEV.to_string())
    }

    /// Whether the engine runs on a thread of this process (see the module comment).
    pub fn in_process(&self) -> bool {
        crate::inproc::chosen(self)
    }

    /// The engine program is needed (it does not run in this process) and is not there.
    pub fn missing_program(&self) -> Option<&Path> {
        (!self.in_process() && !is_executable(&self.engine)).then_some(self.engine.as_path())
    }

    fn check_built(&self) -> Result<(), EngineError> {
        if !is_executable(&self.engine) {
            return Err(EngineError::NotBuilt(self.engine.clone()));
        }
        Ok(())
    }
}

/// The environment the shared-lock wrapper and the engine program get from the configuration
/// ([`Hvx::env`]): the module lock (`HYDO_LOCK`), the device (`HVX_DEV`) and `HYDO_SUDO=1`, each
/// when configured. They are what `libexec/hvx-run` and `hydo-hvx` read; a value the process's
/// environment had reaches them anyway, and one the `hydo` command chose (the side module's lock
/// file) reaches them only this way.
pub fn wrapper_env(e: &hydo_config::engine::Engine) -> Vec<(String, String)> {
    use hydo_config::registry::{HVX_DEV, HYDO_LOCK, HYDO_SUDO};
    let mut v = Vec::new();
    if let Some(l) = &e.lock {
        v.push((HYDO_LOCK.to_string(), l.display().to_string()));
    }
    if let Some(d) = &e.dev {
        v.push((HVX_DEV.to_string(), d.clone()));
    }
    if e.sudo {
        v.push((HYDO_SUDO.to_string(), "1".to_string()));
    }
    v
}

/// The engine program for a release or a tree at `root`: the configured one (`HYDO_HVX_EXPLORE`,
/// a name from the C engine; it names any program with that command line), else
/// `<root>/target/release/hydo-hvx` when a tree has built it, else `<root>/bin/hydo-hvx` (a
/// release).
pub fn program(root: &Path, engine: &hydo_config::engine::Engine) -> PathBuf {
    if let Some(p) = &engine.program {
        return p.clone();
    }
    let tree = root.join("target").join("release").join("hydo-hvx");
    if is_executable(&tree) {
        return tree;
    }
    root.join("bin").join("hydo-hvx")
}

pub(crate) fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

impl ControlledEngine for Hvx {
    fn kind(&self) -> EngineKind {
        EngineKind::Hvx
    }

    fn start_controlled(
        &self,
        spec: &BootSpec,
        boot: &Schedule,
        stderr_log: &Path,
    ) -> Result<ControlledBoot, EngineError> {
        no_guest_disks(spec)?;
        if crate::inproc::chosen(self) {
            return crate::inproc::start_controlled(self, spec, boot, stderr_log);
        }
        self.check_built()?;
        let argv = self.control_argv(spec, "serve", &["--control", "boot"], Some(boot));
        ControlledBoot::start(self.command(&argv), stderr_log)
    }

    fn one_controlled(
        &self,
        spec: &BootSpec,
        schedule: &Schedule,
        stderr_log: &Path,
    ) -> Result<ControlledRun, EngineError> {
        no_guest_disks(spec)?;
        if crate::inproc::chosen(self) {
            return crate::inproc::one_controlled(self, spec, schedule, stderr_log);
        }
        self.check_built()?;
        let argv = self.control_argv(spec, "one", &["--control", "boot"], Some(schedule));
        ControlledRun::start(self.command(&argv), stderr_log)
    }
}

/// Milestone 263: the hvx engine has one block device (the kernel module's), so an image with
/// added disks (`guest.disks`) is refused before any VM (docs/design/devices.md).
fn no_guest_disks(spec: &BootSpec) -> Result<(), EngineError> {
    match crate::image::guest_disks(&spec.image) {
        None => Ok(()),
        Some(_) => Err(EngineError::Unsupported(
            "guest.disks needs a second block device in the hvx kernel module, which is not \
             built: run this image on the Mac or KVM engine (docs/design/devices.md)"
                .into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> BootSpec {
        BootSpec {
            image: "/i/x-disk.img".into(),
            ram_mib: 2048,
            vcpus: 1,
            cpu: crate::CpuLevel::V2,
            cpu_cache: false,
            epoch: hydo_image::EPOCH,
            kernel: "/g/bzImage".into(),
            initrd: Some("/g/initramfs-kafka.cpio.gz".into()),
            outdir: "/o".into(),
            snapshots: crate::SnapshotStore::Memory,
        }
    }

    fn hvx(env: Vec<(String, String)>, extra: Vec<String>, config: &[(&str, &str)]) -> Hvx {
        Hvx {
            engine: "/r/bin/hydo-hvx".into(),
            hvx_run: Some("/r/libexec/hvx-run".into()),
            extra_env: extra,
            env,
            config: hydo_config::Env::from_pairs(config.iter().copied()),
        }
    }

    /// Milestone 494 (tentative number): `sudo` resets the environment, so a configured device
    /// is a word after `sudo env`, from the wrapper's environment or the program's.
    #[test]
    fn the_device_passes_through_sudo() {
        let words = |h: &Hvx| h.argv(&spec(), "serve")[..4].join(" ");
        let side = vec![("HVX_DEV".to_string(), "/dev/hvxsb".to_string())];
        let h = hvx(side.clone(), vec!["HVX_TURN_MARGIN=160".into()], &[]);
        assert_eq!(
            h.argv(&spec(), "serve")[..6].join(" "),
            "/r/libexec/hvx-run sudo env HVX_TURN_MARGIN=160 HVX_DEV=/dev/hvxsb /r/bin/hydo-hvx"
        );
        assert_eq!(h.device(), "/dev/hvxsb");
        let h = hvx(Vec::new(), Vec::new(), &[("HVX_DEV", "/dev/hvxtl")]);
        assert_eq!(words(&h), "/r/libexec/hvx-run sudo env HVX_DEV=/dev/hvxtl");
        // the extra words name it already: not twice
        let h = hvx(side, vec!["HVX_DEV=/dev/hvxew".into()], &[]);
        assert_eq!(words(&h), "/r/libexec/hvx-run sudo env HVX_DEV=/dev/hvxew");
        assert_eq!(h.device(), "/dev/hvxew");
        // no device configured (or an empty one): the command line of before
        for config in [&[][..], &[("HVX_DEV", "")][..]] {
            let h = hvx(Vec::new(), Vec::new(), config);
            assert_eq!(words(&h), "/r/libexec/hvx-run sudo env /r/bin/hydo-hvx");
            assert_eq!(h.device(), "/dev/hvx");
        }
    }
}
