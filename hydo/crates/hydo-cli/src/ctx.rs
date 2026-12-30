//! What every command shares: the platform, the release root and its paths, and the small helpers
//! the Python CLIs had (die, take, the subprocess environment, timestamps).

use std::path::{Path, PathBuf};

/// The platform: which engine runs guests and which images `hydo build` makes. Every command
/// behaves the same on both (M107); only what a platform cannot do differs (`hydo module` and
/// the udev rule exist on Linux only, arm64 images are built on the Mac only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// x86_64 Linux with VT-x: the hvx engine (the Linux release).
    Linux,
    /// Apple Silicon: the hvm engine (the Mac release).
    Mac,
}

impl Platform {
    /// The platform this binary was built for. `HYDO_CLI_PLATFORM=linux|mac` overrides it; the
    /// CLI test uses that to check the other platform's commands that need no engine.
    pub fn detect(cli: &hydo_config::run::Cli) -> Platform {
        match cli.platform {
            Some(hydo_config::run::Platform::Linux) => Platform::Linux,
            Some(hydo_config::run::Platform::Mac) => Platform::Mac,
            None if cfg!(target_os = "macos") => Platform::Mac,
            None => Platform::Linux,
        }
    }
}

pub const OUT: &str = "hydo-out";
pub const PROJECT_OUT: &str = ".hydo";

/// The release root and the paths under it (the release tree mirrors the repository).
pub struct Ctx {
    pub platform: Platform,
    pub root: PathBuf,
    /// The configuration, read once from the environment in `main` (`hydo_config`, M144).
    pub config: hydo_config::Config,
    /// Linux: run x86_64 images on the KVM engine (`--backend kvm` or `HYDO_BACKEND=kvm`)
    /// instead of hvx.
    pub kvm: bool,
    /// The engine was chosen (`--backend`, or `HYDO_BACKEND`); when it was not, `hydo repro` and
    /// `hydo inspect` take the engine the run recorded ([`Ctx::follow_recorded_backend`]).
    pub backend_chosen: bool,
    /// Installed by `cargo install` (no release around the program): the root is this version's
    /// directory of the install cache ([`installed_root`]), which `hydo setup --get` fills.
    pub cargo_installed: bool,
    /// Built in a checkout (`<checkout>/target/.../hydo`, no release around the program): the
    /// checkout. Such a hydo takes its release files from the install cache as a cargo-installed
    /// one does (`cargo_installed` is true too), and `hydo doctor` says so first; with
    /// `HYDO_RELEASE_DIR` (Milestone 301) its root is that release tree instead.
    pub checkout: Option<PathBuf>,
}

impl Ctx {
    pub fn new(config: hydo_config::Config) -> Ctx {
        // the release root: <root>/bin/hydo, symlinks resolved (the Python CLIs used realpath(__file__))
        let exe = std::env::current_exe()
            .and_then(|p| p.canonicalize())
            .unwrap_or_else(|_| PathBuf::from("bin/hydo"));
        let root = exe
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        crate::module::set_host_root(config.cli.host_root.clone());
        let checkout = checkout_of(&exe, &root);
        let tree = release_dir_of(checkout.as_deref(), config.cli.release_dir.as_deref());
        let installed = match tree {
            Some(_) => None,
            None => installed_root(&root, &config.cli.cache.home).or_else(|| {
                checkout
                    .as_ref()
                    .map(|_| version_root(&config.cli.cache.home))
            }),
        };
        let cargo_installed = installed.is_some();
        let root = tree.or(installed).unwrap_or(root);
        let platform = Platform::detect(&config.cli);
        let kvm = platform == Platform::Linux && config.kvm.backend.as_deref() == Some("kvm");
        let backend_chosen = config.kvm.backend.is_some();
        Ctx {
            platform,
            root,
            config,
            kvm,
            backend_chosen,
            cargo_installed,
            checkout,
        }
    }

    /// Choose the engine from `--backend hvx|kvm` (removed from `args`); the default is
    /// `HYDO_BACKEND`, else hvx. The Mac has one engine.
    pub fn take_backend(&mut self, args: &mut Vec<String>) {
        let Some(b) = take(args, "--backend") else {
            if let Some(b) = self.config.kvm.backend.as_deref() {
                if hydo_config::kvm::Backend::parse(b).is_none() {
                    die(&format!("HYDO_BACKEND={b}: expected hvx or kvm"));
                }
            }
            return;
        };
        match (self.platform, hydo_config::kvm::Backend::parse(&b)) {
            (Platform::Linux, Some(hydo_config::kvm::Backend::Kvm)) => self.kvm = true,
            (Platform::Linux, Some(hydo_config::kvm::Backend::Hvx)) => self.kvm = false,
            (Platform::Mac, _) => die("--backend: the Mac has one engine (hvm)"),
            (_, None) => die(&format!("--backend {b}: expected hvx or kvm")),
        }
        self.backend_chosen = true;
    }

    /// `--device PATH` names an hvx device: stop when this run uses another engine (KVM, or
    /// the Mac's), which would ignore it.
    pub fn device_needs_hvx(&self, dev: &str) {
        let other = match self.platform {
            Platform::Linux if !self.kvm => return,
            Platform::Linux => "the KVM engine",
            _ => "the Mac engine",
        };
        die(&format!(
            "--device {dev} names an hvx device (HVX_DEV), but this command runs on {other}"
        ));
    }

    /// Linux without `--backend` or `HYDO_BACKEND`: the engine this machine has. hvx when its
    /// device exists (the module is loaded; a user who cannot open the device runs the engine
    /// through sudo), else KVM when `/dev/kvm` is open to this user. With neither, hvx stays,
    /// and a run stops with [`Ctx::require_hvx`]'s message (`hydo doctor` reports both). Before
    /// 0.3.1 a machine with only KVM fell to hvx, and the run ended at sudo's password prompt.
    pub fn choose_machine_engine(&mut self) {
        self.kvm = self.machine_runs_kvm();
    }

    /// Whether a run here takes the KVM engine, as [`Ctx::choose_machine_engine`] chooses it.
    /// Milestone 535 (tentative number): `hydo build` asks it too, so that an image for KVM gets
    /// the KVM engine's disk limit on a host with `/dev/kvm` and without the hvx module, also
    /// without `HYDO_BACKEND=kvm` (`hydo_build::image::runs_on_kvm`).
    pub fn machine_runs_kvm(&self) -> bool {
        if self.backend_chosen || self.platform != Platform::Linux {
            return self.kvm;
        }
        let hvx = crate::module::host(crate::hvxenv::dev(&self.config.engine));
        hydo_build::image::runs_on_kvm(None, hvx.exists(), kvm_usable)
    }

    /// Before a run on hvx: stop with what to do when its device is not there, instead of
    /// starting the engine under sudo, which can only fail (0.3.1).
    pub fn require_hvx(&self) {
        let dev = crate::hvxenv::dev(&self.config.engine);
        if crate::module::host(&dev).exists() {
            return;
        }
        let kvm = if kvm_usable() {
            "/dev/kvm is usable here: run on the KVM engine with --backend kvm (or export \
             HYDO_BACKEND=kvm)"
        } else if crate::module::host("/dev/kvm").exists() {
            "/dev/kvm is there, but this user cannot open it: add the user to its group \
             (often kvm) to use the KVM engine"
        } else {
            "/dev/kvm is not there either, so the KVM engine cannot run here"
        };
        die(&format!(
            "the hvx engine cannot run: {dev} is not there, because its kernel module is not \
             loaded (hydo module install builds and loads it). {kvm}. `hydo doctor` and \
             `hydo doctor --backend kvm` say what each engine needs."
        ));
    }

    /// `hydo repro <dir>` and `hydo inspect ... <dir>` without `--backend` or `HYDO_BACKEND`: on
    /// Linux, use the engine the run or exploration in `dir` recorded (`hvx` or `kvm`), so that a
    /// KVM run is repeated on KVM (before 0.3.0 it fell back to hvx, which needs the module and
    /// sudo). Anything else (no such directory, no recorded engine, the Mac) changes nothing.
    pub fn follow_recorded_backend(&mut self, dir: &Path) {
        if self.backend_chosen || self.platform != Platform::Linux || !dir.is_dir() {
            return;
        }
        if let Some(b) = recorded_backend(dir) {
            match b.as_str() {
                "kvm" => self.kvm = true,
                "hvx" => self.kvm = false,
                _ => {}
            }
        }
    }

    /// The engine's name in run documents (`hvx`, `kvm` or `hvm`).
    pub fn backend_name(&self) -> &'static str {
        match (self.platform, self.kvm) {
            (Platform::Mac, _) => "hvm",
            (Platform::Linux, true) => "kvm",
            (Platform::Linux, false) => "hvx",
        }
    }

    pub fn p(&self, rel: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in rel.split('/') {
            p.push(part);
        }
        p
    }

    pub fn onboard(&self) -> PathBuf {
        self.p("hydo/onboard")
    }

    pub fn guest(&self) -> PathBuf {
        self.p("guest")
    }

    pub fn libexec(&self) -> PathBuf {
        self.p("libexec")
    }
}

/// The release root of a `hydo` that `cargo install` put into `<prefix>/bin` (Milestone 169,
/// docs/PUBLISHING.md): `<cache home>/versions/<this hydo's version>`, the directory
/// `hydo setup --get` fills with this version's release (Milestone 162), whether it exists yet or
/// not (until it does, `hydo doctor` names what is missing). Recognised by cargo's install record
/// `.crates2.json` in the prefix naming the package `hydo`, and only when the prefix is not an
/// unpacked release itself (no `SHA256SUMS`); every other layout (a release, a test's
/// release-like root, a tree's `target/`) keeps the program's own parent's parent.
pub fn installed_root(prefix: &Path, cache_home: &Path) -> Option<PathBuf> {
    if prefix.join("SHA256SUMS").exists() {
        return None;
    }
    let record = std::fs::read_to_string(prefix.join(".crates2.json")).ok()?;
    if !record.contains("\"hydo ") {
        return None;
    }
    Some(version_root(cache_home))
}

/// This hydo version's directory of the install cache (`<cache home>/versions/<version>`).
fn version_root(cache_home: &Path) -> PathBuf {
    hydo_image::store::Home::new(cache_home.to_path_buf()).version(hydo_image::hydo_version())
}

/// The release tree a hydo built in the source tree `checkout` uses (Milestone 301:
/// `HYDO_RELEASE_DIR`, for a tree whose pinned guest files no published release has yet): the
/// folder `dir` when it is a release tree (it has `SHA256SUMS`). None for a hydo of a release or
/// of a cargo install, which keeps its own files.
pub fn release_dir_of(checkout: Option<&Path>, dir: Option<&Path>) -> Option<PathBuf> {
    checkout?;
    dir.filter(|d| d.join("SHA256SUMS").is_file())
        .map(Path::to_path_buf)
}

/// The checkout a `hydo` was built in, when it runs from that checkout's cargo target directory
/// (`<checkout>/target/release/hydo`, `<checkout>/target/<triple>/release/hydo`) and no release is
/// around it (`root`, the program's parent's parent, has no `SHA256SUMS`). A checkout is a
/// directory with `Cargo.toml`, `hydo/VERSION` and `hydo/crates/hydo-cli`. Such a hydo has none of
/// a release's files (guest kernels, engine programs, tools; the TigerBeetle onboarding found
/// `hydo doctor` failing ten checks and `hydo build` naming version 0.0.0), so it uses the install
/// cache's copy of its own version's release, as a cargo-installed hydo does (Milestone 169).
/// A copy of the program in a release-like prefix (deploy-metal.sh, the rebaseline prefix, the CLI
/// test) is not inside a checkout's target directory and keeps its own root.
///
/// A target directory outside the checkout (`CARGO_TARGET_DIR`) has another parent. Cargo marks
/// every target directory with a `CACHEDIR.TAG` file, so a program inside such a directory is
/// a build, and its checkout is the one it was built from: the crate's source path that cargo
/// gave the build (Milestone 360, open item 179: such a hydo ignored `HYDO_RELEASE_DIR`).
pub fn checkout_of(exe: &Path, root: &Path) -> Option<PathBuf> {
    checkout_of_built(exe, root, BUILT_FROM.map(Path::new))
}

/// The crate's source path of this build ([`checkout_of`]), or None in a release build: the
/// release scripts compile with `--cfg hydo_release`, so a release's programs name no folder of
/// the machine that built them and two builds in two trees give the same bytes (the 0.6.0
/// release: its first two Linux builds differed in this path).
#[cfg(not(hydo_release))]
const BUILT_FROM: Option<&str> = option_env!("CARGO_MANIFEST_DIR");
#[cfg(hydo_release)]
const BUILT_FROM: Option<&str> = None;

/// [`checkout_of`] with the crate's source path of the build (`<checkout>/hydo/crates/hydo-cli`).
pub fn checkout_of_built(exe: &Path, root: &Path, src: Option<&Path>) -> Option<PathBuf> {
    if root.join("SHA256SUMS").exists() {
        return None;
    }
    let is_checkout = |c: &Path| {
        c.join("Cargo.toml").is_file()
            && c.join("hydo").join("VERSION").is_file()
            && c.join("hydo").join("crates").join("hydo-cli").is_dir()
    };
    if let Some(c) = exe
        .ancestors()
        .filter(|a| a.file_name().is_some_and(|n| n == "target"))
        .filter_map(Path::parent)
        .find(|c| is_checkout(c))
    {
        return Some(c.to_path_buf());
    }
    let in_target = exe
        .ancestors()
        .skip(1)
        .any(|a| a.join("CACHEDIR.TAG").is_file());
    let c = src?.parent()?.parent()?.parent()?;
    (in_target && is_checkout(c)).then(|| c.to_path_buf())
}

/// `hydo: <msg>` on stderr and exit with status [`DIE_CODE`] (the stop status unless the command
/// set another).
pub fn die(msg: &str) -> ! {
    die_rc(msg, DIE_CODE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The exit status of a command that stops before it could do what was asked (Milestone 520;
/// `hydo guide workflow`, "Exit statuses"): 2, kept apart from 1, which means only that the
/// command's check failed (a system that broke a property, versions that differ). With
/// `HYDO_STOP_STATUS=1` it is 1, the status of every stop before hydo 0.15.0. `main` sets it from
/// the configuration before any command runs.
pub static STOP: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(2);

/// The status of a stop ([`STOP`]).
pub fn stop_status() -> i32 {
    STOP.load(std::sync::atomic::Ordering::Relaxed)
}

/// Set the status of a stop for this process ([`STOP`], the default of [`DIE_CODE`], and the
/// statuses of the stops of the explorer and of `hydo check-history`). Status 1 only with `1`,
/// the opt-out `HYDO_STOP_STATUS=1`; any other value is 2.
pub fn set_stop_status(code: i32) {
    use std::sync::atomic::Ordering::Relaxed;
    let code = if code == 1 { 1 } else { 2 };
    STOP.store(code, Relaxed);
    DIE_CODE.store(code, Relaxed);
    hydo_explore::DIE_CODE.store(code, Relaxed);
    hydo_history::cli::STOP_STATUS.store(code, Relaxed);
    hydo_compose::STOP_STATUS.store(code, Relaxed);
}

/// The exit status of [`die`]: the stop status ([`STOP`], 2 since Milestone 520, 1 before), or 2
/// inside `hydo ci run` (its status for a run that could not be completed, kept apart from 1, a
/// run that failed by the team's policy), or 5 ([`hydo_explore::REFUSED`]) while `hydo explore`
/// has run no schedule yet (Milestone 328).
pub static DIE_CODE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(2);

/// A stop with [`hydo_explore::REFUSED`] also prints the refusal as one JSON line on stdout
/// (`hydo explore --json`, or stdout that is not a terminal; Milestone 328).
pub static REFUSAL_JSON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn die_rc(msg: &str, rc: i32) -> ! {
    eprintln!("hydo: {msg}");
    if rc == hydo_explore::REFUSED && REFUSAL_JSON.load(std::sync::atomic::Ordering::Relaxed) {
        println!("{}", hydo_explore::refused_line(msg.trim()));
    }
    std::process::exit(rc)
}

/// Remove `flag VALUE` from args and return VALUE (dies without a value).
pub fn take(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    if i + 1 >= args.len() {
        die(&format!("{flag} needs a value"));
    }
    let v = args.remove(i + 1);
    args.remove(i);
    Some(v)
}

/// Milestone 502 (tentative number): `--device PATH` of `hydo run` and `hydo explore`, taken
/// from `argv` (`main` puts it into this process's environment as `HVX_DEV` before the
/// configuration is read). Before, only `HVX_DEV` chose a side module's device (Milestone 494). The device
/// is checked where `HVX_DEV` is: `hydo run` stops when the engine opened another device, and
/// the explorer when a worker's engine did.
pub fn take_device(argv: &mut Vec<String>) -> Option<String> {
    if !matches!(argv.get(1).map(String::as_str), Some("run" | "explore")) {
        return None;
    }
    let mut rest = argv.split_off(2);
    let d = take(&mut rest, "--device");
    argv.append(&mut rest);
    let d = d?;
    if !d.starts_with('/') {
        die(&format!(
            "--device {d}: expected the device's path, such as /dev/hvx or /dev/hvxsb"
        ));
    }
    Some(d)
}

/// Milestone 568 (tentative number): `--leaks` or `--leaks=N` of `hydo run`, `hydo explore`,
/// `hydo repro` and `hydo shrink`: the leak finder's readings, one after every N commands of the
/// workload (1 without `=N`), as the value of `HYDO_LEAKS` that the command and every program
/// it starts read (docs/design/leak-finder.md). Dies on a value that is not a whole number from
/// 1.
pub fn take_leaks(argv: &mut Vec<String>) -> Option<String> {
    if !matches!(
        argv.get(1).map(String::as_str),
        Some("run" | "explore" | "repro" | "shrink")
    ) {
        return None;
    }
    let mut found = None;
    let mut i = 2;
    while i < argv.len() {
        let a = &argv[i];
        let v = if a == "--leaks" {
            Some("1".to_string())
        } else {
            a.strip_prefix("--leaks=").map(str::to_string)
        };
        match v {
            Some(v) => {
                if hydo_config::run::leaks_every(Some(&v)).is_none() {
                    die(&format!(
                        "--leaks={v}: expected the commands between two readings, a whole \
                         number from 1"
                    ));
                }
                found = Some(v);
                argv.remove(i);
            }
            None => i += 1,
        }
    }
    found
}

/// Milestone 568 (tentative number): the leak finder's step of the run recorded in `dir`
/// (`resources.leak_every` of its `result.json`), which `hydo repro <dir>` follows unless
/// `--leaks` or `HYDO_LEAKS` names one: the leak finder's verdict replaces an OK one, so the
/// run repeats only with it.
pub fn recorded_leaks(dir: &Path) -> Option<u64> {
    let r = hydo_results::reader::read_run(&dir.join(hydo_results::RUN_DOC)).ok()?;
    r.resources?.leak_every
}

#[cfg(test)]
mod leaks_tests {
    use super::take_leaks;

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn run_explore_repro_and_shrink_take_leaks() {
        let mut a = words("hydo run img disk=none --leaks=5");
        assert_eq!(take_leaks(&mut a).as_deref(), Some("5"));
        assert_eq!(a, words("hydo run img disk=none"));
        let mut a = words("hydo explore --leaks --seeds 1-4");
        assert_eq!(take_leaks(&mut a).as_deref(), Some("1"));
        assert_eq!(a, words("hydo explore --seeds 1-4"));
        let mut a = words("hydo build --leaks");
        assert_eq!(take_leaks(&mut a), None);
        assert_eq!(a.len(), 3);
    }
}

#[cfg(test)]
mod device_tests {
    use super::take_device;

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn run_and_explore_take_the_device() {
        let mut a = words("hydo run --device /dev/hvxsb --out o disk=none|run");
        assert_eq!(take_device(&mut a).as_deref(), Some("/dev/hvxsb"));
        assert_eq!(a, words("hydo run --out o disk=none|run"));
        let mut a = words("hydo explore --seeds 1-2 --device /dev/hvx");
        assert_eq!(take_device(&mut a).as_deref(), Some("/dev/hvx"));
        assert_eq!(a, words("hydo explore --seeds 1-2"));
        let mut a = words("hydo explore --seeds 1-2");
        assert_eq!(take_device(&mut a), None);
        assert_eq!(a, words("hydo explore --seeds 1-2"));
    }

    #[test]
    fn other_commands_keep_their_words() {
        // the command's own word is never taken for the option
        let mut a = words("hydo build --device /dev/hvxsb");
        assert_eq!(take_device(&mut a), None);
        assert_eq!(a, words("hydo build --device /dev/hvxsb"));
    }
}

/// `os.path.abspath`: absolute and normalised, without resolving symlinks.
pub fn abspath(p: &Path) -> PathBuf {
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

/// `os.path.expanduser("~/...")`.
pub fn home_join(rel: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    Path::new(&home).join(rel)
}

/// `time.strftime(fmt)` in local time.
pub fn strftime(fmt: &str) -> String {
    // SAFETY: localtime_r and strftime write into buffers we own; time(NULL) has no side effects.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let f = std::ffi::CString::new(fmt).unwrap_or_default();
        let mut buf = [0u8; 128];
        let n = libc::strftime(buf.as_mut_ptr().cast(), buf.len(), f.as_ptr(), &tm);
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}

/// `os.access(p, R_OK | W_OK)` and friends.
pub fn access(p: &Path, mode: libc::c_int) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: c is a valid NUL-terminated path.
    unsafe { libc::access(c.as_ptr(), mode) == 0 }
}

/// Whether this user can open `/dev/kvm` (read and write), under the host root of the tests.
pub fn kvm_usable() -> bool {
    let k = crate::module::host("/dev/kvm");
    k.exists() && access(&k, libc::R_OK | libc::W_OK)
}

pub fn getuid() -> u32 {
    // SAFETY: no arguments, no side effects.
    unsafe { libc::getuid() }
}

/// `shutil.which(name) is not None`.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file() && access(p, libc::X_OK))
}

/// Read a text file as Python's `open(p, errors="replace").read()` does (universal newlines).
pub fn read_text(p: &Path) -> std::io::Result<String> {
    let b = std::fs::read(p)?;
    Ok(universal_newlines(&String::from_utf8_lossy(&b)))
}

pub fn universal_newlines(s: &str) -> String {
    if !s.contains('\r') {
        return s.to_string();
    }
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Python's `sorted(glob.glob(pattern))` for a pattern `<dir>/<prefix>*<suffix>` (no other wildcards).
pub fn glob_simple(dir: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| {
                    !n.starts_with('.')
                        && n.starts_with(prefix)
                        && n.ends_with(suffix)
                        && n.len() >= prefix.len() + suffix.len()
                })
                .map(|n| dir.join(n))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Join a relative directory the way Python's `os.path.join(OUT, "explore")` prints it.
pub fn pjoin(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// The engine a run directory (`result.json`) or an exploration directory (`exploration.json`)
/// recorded, if any.
pub fn recorded_backend(dir: &Path) -> Option<String> {
    match hydo_results::read_dir(dir).ok()? {
        hydo_results::Results::Run { run, .. } => run.engine.and_then(|e| e.backend),
        hydo_results::Results::Exploration { doc, .. } => doc.and_then(|d| d.engine.backend),
    }
    .filter(|b| !b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{checkout_of, checkout_of_built, recorded_backend, release_dir_of};
    use std::path::Path;

    /// `hydo repro <run dir>` follows the engine the run recorded (0.3.0): the engine is read from
    /// result.json's `engine.backend`; a directory without one, or without a run, gives none.
    #[test]
    fn the_recorded_engine_is_read_from_a_run_directory() {
        let d = std::env::temp_dir().join(format!("hydo-ctx-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(recorded_backend(&d), None);
        let run = hydo_results::Run {
            engine: Some(hydo_results::Engine {
                backend: Some("kvm".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        hydo_results::write_document(&d.join(hydo_results::RUN_DOC), &run).unwrap();
        assert_eq!(recorded_backend(&d).as_deref(), Some("kvm"));
        hydo_results::write_document(
            &d.join(hydo_results::RUN_DOC),
            &hydo_results::Run::default(),
        )
        .unwrap();
        assert_eq!(recorded_backend(&d), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn checkout(at: &Path) {
        std::fs::create_dir_all(at.join("hydo/crates/hydo-cli")).unwrap();
        std::fs::write(at.join("Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(at.join("hydo/VERSION"), "0.1.0\n").unwrap();
    }

    /// A hydo in a checkout's target directory (also a cross build's) is a checkout build; a copy
    /// in a release-like prefix, a release, or a target directory outside a checkout is not.
    #[test]
    fn checkout_builds_are_recognised() {
        let d = std::env::temp_dir().join(format!("hydo-ctx-checkout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let t = d.join("tree");
        checkout(&t);
        let exe = t.join("target/release/hydo");
        assert_eq!(checkout_of(&exe, &t.join("target")), Some(t.clone()));
        let cross = t.join("target/x86_64-unknown-linux-musl/release/hydo");
        assert_eq!(
            checkout_of(&cross, &t.join("target/x86_64-unknown-linux-musl")),
            Some(t.clone())
        );
        // a release unpacked inside the checkout keeps its own root
        let rel = t.join("target/rel");
        std::fs::create_dir_all(&rel).unwrap();
        std::fs::write(rel.join("SHA256SUMS"), "").unwrap();
        assert_eq!(checkout_of(&rel.join("bin/hydo"), &rel), None);
        // a prefix with the program copied in (deploy-metal.sh, the rebaseline prefix)
        let p = d.join("prefix");
        assert_eq!(checkout_of(&p.join("bin/hydo"), &p), None);
        // a target directory whose parent is not a hydo checkout
        let other = d.join("other");
        std::fs::create_dir_all(other.join("target/release")).unwrap();
        std::fs::write(other.join("Cargo.toml"), "").unwrap();
        assert_eq!(
            checkout_of(&other.join("target/release/hydo"), &other.join("target")),
            None
        );
        // Milestone 360: a target directory outside the checkout (CARGO_TARGET_DIR), marked by
        // cargo's CACHEDIR.TAG, is the build of the checkout it was built from
        let src = t.join("hydo/crates/hydo-cli");
        let out = d.join("scratch/m360-target");
        std::fs::create_dir_all(out.join("debug")).unwrap();
        std::fs::write(
            out.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        let exe = out.join("debug/hydo");
        assert_eq!(checkout_of_built(&exe, &out, Some(&src)), Some(t.clone()));
        // ... and not without the tag (a copy in a prefix), or when the source is gone
        assert_eq!(checkout_of_built(&p.join("bin/hydo"), &p, Some(&src)), None);
        let gone = d.join("gone/hydo/crates/hydo-cli");
        assert_eq!(checkout_of_built(&exe, &out, Some(&gone)), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 301: a hydo built in a source tree takes a release tree from HYDO_RELEASE_DIR;
    /// a folder without SHA256SUMS, or a hydo that is not a checkout's, keeps the default.
    #[test]
    fn a_checkout_build_takes_the_release_tree_it_is_given() {
        let d = std::env::temp_dir().join(format!("hydo-ctx-reldir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let rel = d.join("rel");
        std::fs::create_dir_all(&rel).unwrap();
        let tree = d.join("tree");
        assert_eq!(release_dir_of(Some(&tree), Some(&rel)), None);
        std::fs::write(rel.join("SHA256SUMS"), "").unwrap();
        assert_eq!(release_dir_of(Some(&tree), Some(&rel)), Some(rel.clone()));
        assert_eq!(release_dir_of(None, Some(&rel)), None);
        assert_eq!(release_dir_of(Some(&tree), None), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
