//! The x86_64 image: a read-only ext4 root (p1) made with mke2fs -d from a staged tree, a
//! journaled ext4 data disk (p2), both behind a hand-made MBR. Port of hydo-build's `build()`,
//! with the Linux release's bundled /nix/store (hydo_bridge.py's `use_bundled_store`) and the
//! helpers both architectures share (root.files, root.text, the readers' detection).

use crate::fsx::{self, io_fail, lexists};
use crate::image::{self, MkfsTools};
use crate::pyv::{self, section};
use crate::shell::{self, ShellTools};
use crate::{outln, tool, Ctx, Fail, Io, Prepared, Release};
use hydo_manifest::py;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const NETMODS: &[&str] = &["sch_prio", "sch_netem", "cls_u32"];
pub const FCMODS: &[&str] = &[
    "x_tables",
    "ip_tables",
    "iptable_filter",
    "xt_tcpudp",
    "xt_NFQUEUE",
    "nfnetlink",
    "nfnetlink_queue",
];
pub const NSMODS: &[&str] = &["llc", "stp", "bridge", "veth"];
/// Milestone 434: overlayfs, for `writable: overlay` (hvx's kernel has it as a module; the
/// launcher loads it), and from the fingerprint epoch 11 for an image service's tmpfs with
/// `copy_up` (Milestone 547, tentative number, [`crate::oci::copy_up_tmpfs`]).
pub const OVERLAYMODS: &[&str] = &["overlay"];

const BUSYBOX: &str = "/nix/store/ahw5fkq085k5ppdsylyd475xlxb18pz1-busybox-static-x86_64-unknown-linux-musl-1.37.0/bin/busybox";
pub const MKE2FS: &str =
    "/nix/store/24s0phlx9kly7x7qb8gal3mmn51ndmlx-e2fsprogs-1.47.0-bin/bin/mke2fs";
pub const FAKETIME: &str =
    "/nix/store/fs0gp7zyfjnbvaq82yvwbcsvqh7876d1-libfaketime-0.9.10/bin/faketime";
const IPROUTE2: &str = "/nix/store/dx4fsbxs5v82l9lzmjkpkhx5ygqcwm69-iproute2-6.8.0";
const MODROOT: &str = "/run/current-system/kernel-modules/lib/modules/6.6.35";
const IPTABLES: &str = "/nix/store/xnrrq638db6170pg7dvz84f8nr1q2wvi-iptables-1.8.10";

/// The guest-side /nix/store closures: the host's /nix/store with `nix-store -qR`, or, in the
/// Linux release, guest/store with guest/store-closures.txt (only for the pinned paths the host
/// does not have).
pub struct Store {
    bundle: Option<PathBuf>,
    closures: HashMap<String, Vec<String>>,
}

impl Store {
    pub fn new(ctx: &Ctx) -> Result<Store, Fail> {
        let Release::Linux { root } = &ctx.release else {
            return Ok(Store {
                bundle: None,
                closures: HashMap::new(),
            });
        };
        let guest = root.join("guest");
        let mut closures: HashMap<String, Vec<String>> = HashMap::new();
        let list = guest.join("store-closures.txt");
        let t = crate::read_text(&list)?;
        for line in t.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = py::split_ws(line);
            if f.len() != 2 {
                return Err(Fail::Crash(format!(
                    "{}: a line that is not '<root> <member>': {line}",
                    list.display()
                )));
            }
            closures
                .entry(f[0].to_string())
                .or_default()
                .push(f[1].to_string());
        }
        Ok(Store {
            bundle: Some(guest.join("store")),
            closures,
        })
    }

    fn here(&self, p: &str) -> Option<PathBuf> {
        self.bundle
            .as_ref()
            .map(|b| b.join(p.trim_start_matches('/')))
    }

    /// The path an existence check looks at (hydo-build's view of os.path in the release).
    pub fn view(&self, p: &str) -> PathBuf {
        if p.starts_with("/nix/store/") && !lexists(Path::new(p)) {
            if let Some(h) = self.here(p).filter(|h| lexists(h)) {
                return h;
            }
        }
        PathBuf::from(p)
    }

    /// `closure(path)`: the store paths to copy (host paths), sorted.
    pub fn closure(&self, p: &str) -> Result<Vec<String>, Fail> {
        if self.bundle.is_some() {
            if let Some(ms) = self.closures.get(p) {
                if !Path::new(p).exists() {
                    let mut v: Vec<String> = ms
                        .iter()
                        .filter_map(|x| self.here(x))
                        .map(|x| x.to_string_lossy().into_owned())
                        .collect();
                    v.sort();
                    return Ok(v);
                }
            }
            if which("nix-store").is_none() {
                return Err(Fail::Manifest(format!(
                    "{p}: not in the release's bundled closures, and this machine has no nix-store (root.nix: needs Nix; list the files under root.files: instead)"
                )));
            }
        }
        let out = Command::new("nix-store")
            .arg("-qR")
            .arg(p)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| {
                Fail::Exit(format!(
                    "hydo-build: cannot run nix-store -qR {p} ({e}): root.nix: and the pinned tool closures need Nix on this machine"
                ))
            })?;
        if !out.status.success() {
            return Err(Fail::Exit(format!(
                "hydo-build: nix-store -qR {p} failed ({})",
                image::exit_text(&out.status)
            )));
        }
        let mut v: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        v.sort();
        Ok(v)
    }
}

pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file() && is_exec(p))
}

pub fn is_exec(p: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

/// Run a command; a failure is the Python's CalledProcessError (a plain message here).
pub fn run_ok(cmd: &mut Command, what: &str) -> Result<std::process::Output, Fail> {
    let out = cmd
        .output()
        .map_err(|e| Fail::Exit(format!("hydo-build: cannot run {what}: {e}")))?;
    if !out.status.success() {
        let _ = std::io::Write::write_all(&mut std::io::stderr(), &out.stderr);
        return Err(Fail::Exit(format!(
            "hydo-build: {what} failed ({})",
            image::exit_text(&out.status)
        )));
    }
    Ok(out)
}

// ------------------------------------------------------------------ readers (hydo-read/hydo-check)
fn word_char_before(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"_./-".contains(&c)
}

fn word_char_after(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"_-".contains(&c)
}

/// `READERS_RE.search(text)`: `(?<![A-Za-z0-9_./-])hydo-(read|check)(?![A-Za-z0-9_-])`.
pub fn readers_search(b: &[u8]) -> bool {
    words_search(b, &[&b"hydo-read"[..], &b"hydo-check"[..]])
}

/// One of `words` as a command word (the same boundaries as `readers_search`).
pub fn words_search(b: &[u8], words: &[&[u8]]) -> bool {
    for &word in words {
        let mut i = 0;
        while i + word.len() <= b.len() {
            if &b[i..i + word.len()] == word {
                let before_ok = i == 0 || !word_char_before(b[i - 1]);
                let after_ok = i + word.len() == b.len() || !word_char_after(b[i + word.len()]);
                if before_ok && after_ok {
                    return true;
                }
            }
            i += 1;
        }
    }
    false
}

fn walk_strings(x: &Value, found: &dyn Fn(&[u8]) -> bool) -> bool {
    match x {
        Value::Object(o) => o.iter().any(|(k, v)| {
            !["description", "msg", "name"].contains(&k.as_str()) && walk_strings(v, found)
        }),
        Value::Array(a) => a.iter().any(|v| walk_strings(v, found)),
        Value::String(s) => found(s.as_bytes()),
        _ => false,
    }
}

/// `uses_readers(m)`: a command of the manifest (or a file of its hydo/ folder) calls hydo-read
/// or hydo-check.
pub fn uses_readers(m: &Value) -> Result<bool, Fail> {
    uses_program(m, &readers_search)
}

/// `uses_sql(m)`: a command of the manifest (or a file of its hydo/ folder) calls hydo-sql, the
/// ready-made SQL workloads and checks; /bin/hydo-sql is staged only then, so no other image
/// changes.
pub fn uses_sql(m: &Value) -> Result<bool, Fail> {
    uses_program(m, &|b: &[u8]| words_search(b, &[&b"hydo-sql"[..]]))
}

/// `uses_drive(m)`: a command of the manifest (or a file of its hydo/ folder) calls hydo-drive, the
/// ready-made client of `hydo onboard --auto`; /bin/hydo-drive is staged only then, so no other
/// image changes.
pub fn uses_drive(m: &Value) -> Result<bool, Fail> {
    uses_program(m, &|b: &[u8]| words_search(b, &[&b"hydo-drive"[..]]))
}

/// `uses_own_clock(m)` (Milestone 372): a service has `clock: own`, so the image needs
/// `/bin/hydo-clock`.
pub fn uses_own_clock(m: &Value) -> bool {
    m["services"]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s["clock"].as_str() == Some("own")))
}

fn uses_program(m: &Value, found: &dyn Fn(&[u8]) -> bool) -> Result<bool, Fail> {
    if walk_strings(m, found) {
        return Ok(true);
    }
    let dirs: Vec<String> = m
        .get("_compose")
        .filter(|c| py::truthy(c))
        .and_then(|c| c.get("_folder"))
        .filter(|f| py::truthy(f))
        .and_then(|f| f.get("_dirs"))
        .and_then(Value::as_object)
        .map(|o| o.values().map(py::str_of).collect())
        .unwrap_or_default();
    let mut dirs = dirs;
    dirs.sort();
    for d in dirs {
        for w in fsx::walk(Path::new(&d))? {
            for f in &w.files {
                let p = w.dir.join(f);
                if let Ok(md) = std::fs::metadata(&p) {
                    if md.is_file() && md.len() <= (64 << 20) {
                        let b = std::fs::read(&p).map_err(|e| io_fail("cannot read", &p, e))?;
                        if found(&b) {
                            return Ok(true);
                        }
                    }
                }
            }
        }
    }
    Ok(false)
}

// ------------------------------------------------------------------ shared staging
/// `os.path.expanduser` of `~` and `~/...`.
pub fn expanduser(p: &str) -> String {
    if p == "~" || p.starts_with("~/") {
        if let Ok(h) = std::env::var("HOME") {
            return format!("{}{}", h.trim_end_matches('/'), &p[1..]);
        }
    }
    p.to_string()
}

/// `os.path.join(R, rel.lstrip("/"))`.
pub fn under(r: &Path, rel: &str) -> PathBuf {
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() {
        let mut s = r.as_os_str().to_os_string();
        s.push("/");
        PathBuf::from(s)
    } else {
        r.join(rel)
    }
}

/// The services' own file systems (services[].storage with size_mib), each an empty journaled
/// ext4 image (Milestone 422: without lost+found, so its root is empty) `<prefix>-<service>.img` in the build directory, in the manifest's order: the
/// logical partitions /dev/vda5, /dev/vda6, ... of the data disk (docs/design/storage-faults.md).
pub fn volume_images(
    ctx: &Ctx,
    mk: &MkfsTools,
    m: &Value,
    name: &str,
    bdir: &Path,
    prefix: &str,
) -> Result<Vec<(PathBuf, u64)>, Fail> {
    let mut out = Vec::new();
    for (svc, st, _) in hydo_manifest::storage::volumes(m) {
        let mib = st.size_mib.unwrap_or(0);
        let img = bdir.join(format!("{prefix}-{svc}.img"));
        image::mkfs(
            ctx,
            mk,
            &img,
            mib,
            &image::uuid_from(name, &format!("vol-{svc}")),
            &image::uuid_from(name, &format!("vol-{svc}-hash")),
            None,
            true,
        )?;
        // Milestone 422: an empty root, as Docker's new volume (no lost+found)
        image::remove_lost_found(&img)?;
        image::zero_times(&img, true)?;
        out.push((img, mib));
    }
    Ok(out)
}

/// The base directories, then root.dirs.
pub fn make_dirs(m: &Value, r: &Path) -> Result<(), Fail> {
    let root = section(m, "root")?;
    let mut ds: Vec<String> = [
        "bin",
        "sbin",
        "proc",
        "sys",
        "dev",
        "data",
        "tmp",
        "etc/hydo",
        "lib/modules",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    for d in pyv::items(pyv::get(root, "dirs")?, "root.dirs")? {
        ds.push(
            pyv::need_str(&d, "root.dirs")?
                .trim_start_matches('/')
                .to_string(),
        );
    }
    for d in ds {
        fsx::makedirs(&under(r, &d))?;
    }
    Ok(())
}

/// The busybox applets the project's commands may call by name, as links to busybox.
pub fn link_applets(r: &Path, applets: &[String]) -> Result<(), Fail> {
    for a in applets {
        let p = r.join("bin").join(a);
        if !lexists(&p) {
            std::os::unix::fs::symlink("busybox", &p).map_err(|e| io_fail("cannot link", &p, e))?;
        }
    }
    Ok(())
}

/// root.files: and root.text: into the staged tree; `exists` is the view the source check uses.
pub fn stage_files(
    m: &Value,
    manifest_path: &str,
    r: &Path,
    exists: &dyn Fn(&str) -> bool,
) -> Result<(), Fail> {
    let root = section(m, "root")?;
    let mdir = py::dirname(&py::abspath(manifest_path));
    for e in pyv::items(pyv::get(root, "files")?, "root.files")? {
        let o = match &e {
            Value::Object(o) if o.contains_key("src") && o.contains_key("dst") => o,
            _ => {
                return Err(Fail::Manifest(
                    "root.files: each entry needs src and dst".into(),
                ))
            }
        };
        let mut src = expanduser(&py::str_of(&o["src"]));
        if !src.starts_with('/') {
            src = format!("{}/{}", mdir.trim_end_matches('/'), src);
        }
        // a symbolic link is copied as a link, so its target need not be on the build machine
        // (a link to /opt/... or to /run in the guest; Milestone 256)
        if !exists(&src) && !fsx::is_link(Path::new(&src)) {
            return Err(Fail::Manifest(format!("root.files: {src} does not exist")));
        }
        let dst = under(r, &py::str_of(&o["dst"]));
        fsx::copy_into(Path::new(&src), &dst)?;
        if let Some(mode) = o.get("mode") {
            let t = py::str_of(mode);
            let v = hydo_manifest::composer::py_int(&t, 8).map_err(|_| {
                Fail::Crash(format!(
                    "root.files: mode {} is not an octal number",
                    py::repr(mode)
                ))
            })?;
            fsx::chmod(&dst, v as u32)?;
        }
    }
    if let Some(t) = pyv::get(root, "text")? {
        match t {
            Value::Object(o) => {
                for (dst, content) in o {
                    let p = under(r, dst);
                    if let Some(par) = p.parent() {
                        fsx::makedirs(par)?;
                    }
                    let c = pyv::need_str(content, "root.text")?;
                    fsx::write_text(&p, c)?;
                }
            }
            v if !py::truthy(v) => {}
            v => {
                return Err(Fail::Crash(format!(
                    "root.text: a {} where a mapping of paths to contents was expected",
                    py::type_name(v)
                )))
            }
        }
    }
    Ok(())
}

/// /etc/hosts, /etc/passwd and /etc/group unless the project gave them.
pub fn default_etc(r: &Path, hosts: &str) -> Result<(), Fail> {
    for (name, content) in [
        ("etc/hosts", hosts),
        ("etc/passwd", "root:x:0:0:root:/tmp:/bin/sh\n"),
        ("etc/group", "root:x:0:\n"),
    ] {
        let p = r.join(name);
        if !p.exists() {
            fsx::write_text(&p, content)?;
        }
    }
    Ok(())
}

/// Milestone 431 (`guest.resolv_conf`, from the fingerprint epoch 8): the guest's
/// /etc/resolv.conf ([`crate::shell::RESOLV_CONF`], with a nameserver from the epoch 11:
/// [`crate::shell::resolv_conf_text`], Milestone 552, tentative number) unless the project gave
/// one.
pub fn default_resolv(r: &Path, m: &serde_json::Value) -> Result<(), Fail> {
    let p = r.join("etc/resolv.conf");
    if crate::shell::resolv_conf_on(m) && !p.exists() && !p.is_symlink() {
        fsx::write_text(&p, crate::shell::resolv_conf_text(hydo_image::EPOCH))?;
    }
    Ok(())
}

/// manifest.sh, prelude.sh, hydo.yaml and the params file (and the files of the `guest:` keys
/// that the engines read) of an image for `arch` (`x86_64` or `arm64`).
pub fn write_compiled(
    ctx: &Ctx,
    p: &Prepared,
    manifest_path: &str,
    r: &Path,
    t: &ShellTools,
    arch: &str,
) -> Result<(), Fail> {
    let (ms, pre) = shell::compile_shell(ctx, &p.data, &p.loaded.service_order, t)?;
    fsx::write_text(&r.join("etc/hydo/manifest.sh"), &ms)?;
    fsx::write_text(&r.join("etc/hydo/prelude.sh"), &pre)?;
    fsx::copy_file(Path::new(manifest_path), &r.join("etc/hydo/hydo.yaml"))?;
    if !p.loaded.params.is_empty() {
        let mut kv = p.loaded.params.clone();
        kv.sort();
        let t: String = kv.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        fsx::write_text(&r.join("etc/hydo/params"), &t)?;
    }
    // Milestone 263: `guest.disks`, the added disks the engines attach (docs/design/devices.md);
    // nothing is written without them, so other images keep their bytes
    if let Some(t) = disks_line(&p.data) {
        fsx::write_text(&r.join("etc/hydo/disks"), &format!("{t}\n"))?;
    }
    // Milestone 274: `guest.branch_tick`, the KVM engine's interrupt for loops without exits
    // (docs/design/exit-free-loops.md); nothing is written without it, so other images keep
    // their bytes
    if branch_tick(&p.data) {
        fsx::write_text(
            &r.join("etc/hydo/branch-tick"),
            &format!("{BRANCH_TICK_PERIOD}\n"),
        )?;
    }
    // Milestone 454: `guest.clock_jitter`, a seeded amount at each read of the guest's clock (hvx
    // and KVM, and the Mac engine since Milestone 481), and `guest.work_clock`, the KVM engine's clock that counts the guest's branches;
    // nothing is written without them, so other images keep their bytes
    if clock_jitter(&p.data) {
        fsx::write_text(&r.join("etc/hydo/clock-jitter"), "on\n")?;
    }
    if work_clock(&p.data) {
        fsx::write_text(
            &r.join("etc/hydo/work-clock"),
            &format!("{WORK_CLOCK_NS_PER_BRANCH}\n"),
        )?;
    }
    // Milestone 528 (tentative number): the files of the run's folder that the test names, which
    // a power cut carries (`guest.files_after_cut`, the default from the fingerprint epoch 10);
    // nothing is written without them, so other images keep their bytes; with the client on its
    // own partition the file is there, beside the composer's plan (`crate::client`)
    let carry = carry_text(&p.data, manifest_path, arch);
    if !carry.is_empty() && !crate::client::enabled(&p.data) {
        fsx::write_text(&r.join(hydo_image::CARRY_PATH), &carry)?;
    }
    // Milestones 319 and 323: `guest.exact_tick`, how the hvx engine's guest kernel keeps time
    // (MANIFEST.md, "The guest's timer tick on hvx"). M319 wrote `jiffies` for the key; from the
    // fingerprint epoch 5 the key and its default write `tsc`. Nothing is written with `false`.
    if let Some(w) = guest_clock(&p.data, arch) {
        fsx::write_text(&r.join("etc/hydo/exact-tick"), &format!("{w}\n"))?;
    }
    Ok(())
}

/// Whether a power cut carries the files of the run's folder that the test names, for an image
/// of `arch` built by this hydo (Milestone 528, tentative number): `guest.files_after_cut`, or
/// without the key the default of the fingerprint epoch ([`hydo_image::EpochDefaults::files_after_cut`]).
pub fn files_after_cut(data: &Value, arch: &str) -> bool {
    hydo_manifest::carry::key(data)
        .unwrap_or_else(|| hydo_image::defaults(hydo_image::EPOCH, arch).files_after_cut)
}

/// The folder of the manifest at `manifest_path`, which holds its `workload/` and `checks/`.
pub fn manifest_dir(manifest_path: &str) -> std::path::PathBuf {
    let p = Path::new(manifest_path);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    abs.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The text of the image's `/etc/hydo/carry` ([`hydo_image::CARRY_PATH`]): the names of the run's
/// folder that the test names, one per line, when a power cut carries them; empty otherwise.
pub fn carry_text(data: &Value, manifest_path: &str, arch: &str) -> String {
    if !files_after_cut(data, arch) {
        return String::new();
    }
    hydo_manifest::carry::file_text(&hydo_manifest::carry::names(
        data,
        &manifest_dir(manifest_path),
    ))
}

/// The word of `/etc/hydo/exact-tick` for an image of `arch` built by this hydo (Milestone 323):
/// `tsc` with `guest.exact_tick: true`, and without the key when the fingerprint epoch's default
/// says so ([`hydo_image::EpochDefaults::exact_tick`], an x86_64 image from epoch 5); None with
/// `false`. hvx then boots the guest with `tsc=reliable` and a TSC step of 1 us.
pub fn guest_clock(data: &Value, arch: &str) -> Option<&'static str> {
    let key = data
        .get("guest")
        .and_then(|g| g.get("exact_tick"))
        .and_then(Value::as_bool);
    key.unwrap_or_else(|| hydo_image::defaults(hydo_image::EPOCH, arch).exact_tick)
        .then_some("tsc")
}

/// The branch tick's period, in the guest's user-mode conditional branches without an exit, that
/// an image with `guest.branch_tick: true` records (Milestone 274). An image keeps the period it
/// was built with.
pub const BRANCH_TICK_PERIOD: u64 = 1 << 26;

/// Whether the manifest turns the branch tick on (`guest.branch_tick: true`).
pub fn branch_tick(data: &Value) -> bool {
    data.get("guest")
        .and_then(|g| g.get("branch_tick"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Whether the manifest asks for seeded clock reads (`guest.clock_jitter: true`, Milestone 454).
pub fn clock_jitter(data: &Value) -> bool {
    guest_flag(data, "clock_jitter")
}

/// The nanoseconds that one of the guest's user-mode conditional branches adds to the KVM
/// engine's clock with `guest.work_clock: true` (Milestone 454). An image keeps the value it was
/// built with.
pub const WORK_CLOCK_NS_PER_BRANCH: u64 = 2;

/// Whether the manifest asks for the KVM engine's clock that counts the guest's work
/// (`guest.work_clock: true`, Milestone 454).
pub fn work_clock(data: &Value) -> bool {
    guest_flag(data, "work_clock")
}

fn guest_flag(data: &Value, key: &str) -> bool {
    data.get("guest")
        .and_then(|g| g.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `guest.disks` as the engines read it: `<size_mib>:<volatile|none>` per disk, in order, joined
/// by commas (Milestone 263). None without added disks.
pub fn disks_line(data: &Value) -> Option<String> {
    let d = data.get("guest")?.get("disks")?.as_array()?;
    if d.is_empty() {
        return None;
    }
    let one = |x: &Value| {
        let mib = x.get("size_mib").and_then(Value::as_u64).unwrap_or(0);
        let cache = x.get("cache").and_then(Value::as_str).unwrap_or("volatile");
        format!("{mib}:{cache}")
    };
    Some(d.iter().map(one).collect::<Vec<_>>().join(","))
}

/// `tls:` (src/tls.rs): the certificates, the guest's trust and host names into the staged root
/// `r`, the trust variables into the manifest's env (before it is compiled); what image services
/// need is returned for `oci::stage_with`. Nothing without `tls:`.
pub fn tls_stage(
    data: &mut Value,
    eps: &[crate::tls::Endpoint],
    r: &Path,
    io: &mut Io,
) -> Result<Option<crate::oci::TlsTrust>, Fail> {
    if eps.is_empty() {
        return Ok(None);
    }
    let pki = crate::tls::make(&py::str_of(&data["name"]), eps);
    crate::tls::stage_root(r, eps, &pki)?;
    crate::tls::add_env(data);
    for e in eps {
        outln(
            io,
            &format!(
                "hydo-build: {} serves TLS on {}:{} for {} (test CA /etc/hydo/tls/ca.pem)",
                e.name,
                e.addr,
                e.port,
                e.hosts.join(", ")
            ),
        );
    }
    Ok(Some(crate::oci::TlsTrust {
        ca_pem: pki.ca_pem,
        host_lines: crate::tls::host_lines(eps),
    }))
}

/// The prebuilt helper copied into the root with mode 755.
pub fn put_exec(src: &str, dst: &Path) -> Result<(), Fail> {
    fsx::copy_file(Path::new(src), dst)?;
    fsx::chmod(dst, 0o755)
}

// ------------------------------------------------------------------ build
/// The store paths that the root gets for `roots` (root.nix, iproute2, iptables), one entry per
/// store path name, in name order (the order of a closure taken from /nix/store alone). A machine
/// with Nix and the release's bundled closures (M140) can reach the same store path twice, once in
/// /nix/store and once in the bundle; both hold the same content, and copying it twice would
/// write into the first copy's read-only directories.
pub fn closure_paths(store: &Store, roots: &[String]) -> Result<Vec<String>, Fail> {
    let mut by_name = std::collections::BTreeMap::new();
    for n in roots {
        for p in store.closure(n)? {
            let name = Path::new(&p)
                .file_name()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.clone());
            let keep = by_name.get(&name).is_some_and(|q: &String| {
                q.starts_with("/nix/store/") || !p.starts_with("/nix/store/")
            });
            if !keep {
                by_name.insert(name, p);
            }
        }
    }
    Ok(by_name.into_values().collect())
}

/// The bytes that `du` counts for a file or a tree, without following symbolic links (0 for a
/// path that is missing).
fn du_bytes(p: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let Ok(md) = std::fs::symlink_metadata(p) else {
        return 0;
    };
    let mut n = md.blocks() * 512;
    if md.is_dir() {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                n += du_bytes(&e.path());
            }
        }
    }
    n
}

/// Milestone 407: what the build puts into the root besides the image services' trees, in bytes
/// as `du` counts them, for [`crate::oci::x86_disk_refusal`] before anything is staged: the store
/// closures that the build copies, busybox, hvx_seedrng and hydo's programs that the manifest
/// uses, `root.files`, and 3 MiB for the kernel modules, /etc and the directories. The RocketMQ
/// root had 76 MiB of closures and 13 MiB of the rest beside its tree of 383 MiB.
pub fn root_base_bytes(ctx: &Ctx, m: &Value, manifest_path: &str, bdir: &Path) -> u64 {
    let Ok(store) = Store::new(ctx) else {
        return 0;
    };
    let faults = shell::fault_kinds(m);
    let want_tc = faults.iter().any(|f| f == "network" || f == "oneway");
    let mut roots: Vec<String> = Vec::new();
    if let Ok(Some(n)) = section(m, "root").and_then(|r| pyv::get(r, "nix")) {
        if let Ok(items) = pyv::items(Some(n), "root.nix") {
            roots.extend(items.iter().map(py::str_of));
        }
    }
    if want_tc || shell::has_netns(m) {
        roots.push(ctx.inputs.iproute2.or(IPROUTE2));
    }
    let freeze = faults.iter().any(|f| f == "freeze");
    if freeze {
        roots.push(ctx.inputs.iptables.or(IPTABLES));
    }
    let mut n: u64 = closure_paths(&store, &roots)
        .unwrap_or_default()
        .iter()
        .map(|p| du_bytes(Path::new(p)))
        .sum();
    let at = |input: &hydo_config::build::Input, name: &str| {
        du_bytes(&store.view(&input.or(&bdir.join(name).to_string_lossy())))
    };
    n += du_bytes(&store.view(&ctx.inputs.busybox.or(BUSYBOX)));
    n += at(&ctx.inputs.seedrng, "hvx_seedrng");
    if uses_readers(m).unwrap_or(false) {
        n += at(&ctx.inputs.read_bin, "hydo-read");
    }
    if uses_own_clock(m) {
        n += at(&ctx.inputs.clockbin, "hydo-clock");
    }
    if uses_sql(m).unwrap_or(false) {
        n += at(&ctx.inputs.sql_bin, "hydo-sql");
    }
    if uses_drive(m).unwrap_or(false) {
        n += at(&ctx.inputs.drive_bin, "hydo-drive");
    }
    if freeze {
        n += at(&ctx.inputs.fcbin, "hydo_fc");
    }
    if shell::has_world(m) {
        n += at(&ctx.inputs.worldbin, "hydo-world");
    }
    let mdir = py::dirname(&py::abspath(manifest_path));
    if let Ok(Some(files)) = section(m, "root").and_then(|r| pyv::get(r, "files")) {
        for e in pyv::items(Some(files), "root.files").unwrap_or_default() {
            let mut src = expanduser(&py::str_of(e.get("src").unwrap_or(&Value::Null)));
            if !src.starts_with('/') {
                src = format!("{}/{}", mdir.trim_end_matches('/'), src);
            }
            n += du_bytes(Path::new(&src));
        }
    }
    n + (3 << 20)
}

/// Open item 98 (Milestone 407): a store path of the Linux release that is still in its
/// `guest/store.tar`, because `hydo setup` has not unpacked it. The message said only `set
/// HYDO_IPROUTE2`, and five onboardings (Blnk, Gitea, Iggy, Restate, rqlite) unpacked the tar by
/// hand.
fn store_hint(ctx: &Ctx, f: Fail) -> Fail {
    let Release::Linux { root } = &ctx.release else {
        return f;
    };
    let tar = root.join("guest/store.tar");
    match f {
        Fail::Exit(m)
            if m.contains("/nix/store/") && tar.is_file() && !root.join("guest/store").exists() =>
        {
            Fail::Exit(format!(
                "{m}. The release keeps that store path in {}, which `{} setup` unpacks once \
                 into guest/store: run it, then build again",
                tar.display(),
                root.join("bin/hydo").display()
            ))
        }
        f => f,
    }
}

/// hydo-build's `build(m, manifest_path, out, bdir, params, oci)`.
pub fn build(
    ctx: &Ctx,
    p: &mut Prepared,
    manifest_path: &str,
    out: &str,
    bdir: &Path,
    io: &mut Io,
) -> Result<(), Fail> {
    let store = Store::new(ctx)?;
    let isfile = |x: &str| store.view(x).is_file();
    let isdir = |x: &str| store.view(x).is_dir();
    let busybox = tool(&ctx.inputs.busybox, BUSYBOX, isfile)?;
    let seedrng = tool(
        &ctx.inputs.seedrng,
        &bdir.join("hvx_seedrng").to_string_lossy(),
        isfile,
    )?;
    let mke2fs = tool(&ctx.inputs.mke2fs, MKE2FS, isfile)?;
    let faketime = tool(&ctx.inputs.faketime, FAKETIME, isfile)?;
    let m = p.data.clone();
    let faults = shell::fault_kinds(&m);
    let want_tc = faults.iter().any(|f| f == "network" || f == "oneway");
    let netns = shell::has_netns(&m);
    let mut iproute2 = None;
    let mut modroot = None;
    if want_tc || netns {
        iproute2 = Some(
            tool(&ctx.inputs.iproute2, IPROUTE2, |x| {
                isfile(&format!("{x}/bin/tc"))
            })
            .map_err(|f| store_hint(ctx, f))?,
        );
        modroot = Some(tool(&ctx.inputs.modroot, MODROOT, isdir)?);
    }
    let mut iptables = None;
    let mut fcbin = None;
    if faults.iter().any(|f| f == "freeze") {
        iptables = Some(
            tool(&ctx.inputs.iptables, IPTABLES, |x| {
                isfile(&format!("{x}/bin/xtables-legacy-multi"))
            })
            .map_err(|f| store_hint(ctx, f))?,
        );
        fcbin = Some(tool(
            &ctx.inputs.fcbin,
            &bdir.join("hydo_fc").to_string_lossy(),
            isfile,
        )?);
        modroot = Some(tool(&ctx.inputs.modroot, MODROOT, isdir)?);
    }
    // Milestone 434: `writable: overlay` services need overlayfs, a module of hvx's kernel.
    // Milestone 547 (tentative number): from the fingerprint epoch 11 a tmpfs with copy_up of an
    // image service needs it too, for the launcher's overlay there on hvx
    let overlay = p.oci.iter().any(|o| o.overlay)
        || (hydo_image::defaults(hydo_image::EPOCH, "x86_64").oci_overlayfs
            && crate::oci::copy_up_tmpfs(&p.oci));
    if overlay {
        modroot = Some(tool(&ctx.inputs.modroot, MODROOT, isdir)?);
    }
    let mut world = None;
    let tls_eps = crate::tls::endpoints(&m);
    if shell::has_world(&m) {
        world = Some(if tls_eps.is_empty() {
            tool(
                &ctx.inputs.worldbin,
                &bdir.join("hydo-world").to_string_lossy(),
                isfile,
            )?
        } else {
            // the program with the TLS front (hydo/crates/hydo-world/build.sh, HYDO_WORLD_TLS=1)
            tool(
                &ctx.inputs.worldbin_tls,
                &bdir.join("hydo-world-tls").to_string_lossy(),
                isfile,
            )?
        });
    }
    let rootsec = section(&m, "root")?;
    let r = bdir.join(format!("{out}-root"));
    let mut roots: Vec<String> = Vec::new();
    for n in pyv::items(pyv::get(rootsec, "nix")?, "root.nix")? {
        roots.push(py::str_of(&n));
    }
    roots.extend(iproute2.clone());
    roots.extend(iptables.clone());
    let paths = closure_paths(&store, &roots)?;
    let stamp = bdir.join(format!("{out}-root.closures"));
    let joined = paths.join("\n");
    let name = py::str_of(&m["name"]);
    let mk = MkfsTools {
        mke2fs: mke2fs.clone(),
        faketime: faketime.clone(),
    };
    let disk = bdir.join(format!("{out}-disk.img"));
    // Milestone 409: with client.partition the root and data partitions are a function of the
    // key below; a build with the last build's key writes only the client partition
    let client = crate::client::enabled(&m);
    let key = if client {
        let mut tools: Vec<&str> = vec![&busybox, &seedrng, &mke2fs, &faketime];
        for t in [&iproute2, &modroot, &iptables, &fcbin, &world] {
            tools.extend(t.as_deref());
        }
        let k =
            crate::client::system_key(ctx, p, manifest_path, "x86_64", out, bdir, &joined, &tools)?;
        if !p.full {
            if let Some(last) = crate::client::last(bdir, out, "x86_64", &k, &disk) {
                if quick(
                    ctx,
                    p,
                    manifest_path,
                    out,
                    bdir,
                    &mk,
                    &name,
                    &disk,
                    &k,
                    &last,
                    io,
                )? {
                    return Ok(());
                }
                outln(
                    io,
                    "hydo-build: the last image is not the one its record names: building every part",
                );
            }
        }
        Some(k)
    } else {
        None
    };
    crate::client::remove_record(bdir, out, "x86_64");
    fsx::remove_leftovers(bdir);
    let reuse = r.is_dir()
        && stamp.exists()
        && std::fs::read(&stamp)
            .map(|b| b == joined.as_bytes())
            .unwrap_or(false);
    if reuse {
        outln(
            io,
            &format!("hydo-build: reusing the staged closures in {}", r.display()),
        );
        for e in std::fs::read_dir(&r).map_err(|e| io_fail("cannot list", &r, e))? {
            let e = e.map_err(|er| io_fail("cannot list", &r, er))?;
            if e.file_name() != "nix" {
                // Milestone 456 (tentative number): removed while the build goes on
                fsx::remove_later(&e.path(), bdir)?;
            }
        }
    } else {
        if r.is_dir() {
            fsx::remove_later(&r, bdir)?;
        }
        std::fs::create_dir_all(r.join("nix/store"))
            .map_err(|e| io_fail("cannot create", &r, e))?;
        for sp in &paths {
            run_ok(
                Command::new("cp")
                    .arg("-a")
                    .arg(sp)
                    .arg(format!("{}/", r.join("nix/store").display())),
                &format!("cp -a {sp}"),
            )?;
        }
        fsx::write_text(&stamp, &joined)?;
        outln(
            io,
            &format!("hydo-build: staged {} store paths", paths.len()),
        );
    }
    crate::step_time(ctx, io, "the store paths");
    make_dirs(&m, &r)?;
    put_exec(&busybox, &r.join("bin/busybox"))?;
    put_exec(&seedrng, &r.join("bin/hvx_seedrng"))?;
    let lst = run_ok(Command::new(&busybox).arg("--list"), "busybox --list")?;
    let applets: Vec<String> = String::from_utf8_lossy(&lst.stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    link_applets(&r, &applets)?;
    if uses_readers(&m)? {
        let rb = tool(
            &ctx.inputs.read_bin,
            &bdir.join("hydo-read").to_string_lossy(),
            isfile,
        )?;
        put_exec(&rb, &r.join("bin/hydo-read"))?;
        std::os::unix::fs::symlink("hydo-read", r.join("bin/hydo-check"))
            .map_err(|e| io_fail("cannot link", &r, e))?;
        outln(
            io,
            &format!(
                "hydo-build: staged /bin/hydo-read and /bin/hydo-check (sha256 {})",
                &fsx::sha(Path::new(&rb))?[..16]
            ),
        );
    }
    // Milestone 372: a service with `clock: own` starts under hydo-clock; an image without such
    // a service has no new file. Milestone 379: an image of `guest.kernel: containers`, the
    // kernels that the KVM engine boots for `clock: own`, gets the build with the feature `words`,
    // which reaches the traced memory without process_vm_readv; every other image keeps
    // Milestone 372's build and its bytes
    if uses_own_clock(&m) {
        let words = crate::record::kernel_variant(&m, &p.oci, "x86_64").as_deref()
            == Some(hydo_image::kernels::CONTAINERS);
        let (input, name) = if words {
            (&ctx.inputs.clockbin_words, "hydo-clock-words")
        } else {
            (&ctx.inputs.clockbin, "hydo-clock")
        };
        let cb = tool(input, &bdir.join(name).to_string_lossy(), isfile)?;
        put_exec(&cb, &r.join("bin/hydo-clock"))?;
        outln(
            io,
            &format!(
                "hydo-build: staged /bin/hydo-clock (sha256 {})",
                &fsx::sha(Path::new(&cb))?[..16]
            ),
        );
    }
    if uses_sql(&m)? {
        let sb = tool(
            &ctx.inputs.sql_bin,
            &bdir.join("hydo-sql").to_string_lossy(),
            isfile,
        )?;
        put_exec(&sb, &r.join("bin/hydo-sql"))?;
        outln(
            io,
            &format!(
                "hydo-build: staged /bin/hydo-sql (sha256 {})",
                &fsx::sha(Path::new(&sb))?[..16]
            ),
        );
    }
    if uses_drive(&m)? {
        let db = tool(
            &ctx.inputs.drive_bin,
            &bdir.join("hydo-drive").to_string_lossy(),
            isfile,
        )?;
        put_exec(&db, &r.join("bin/hydo-drive"))?;
        outln(
            io,
            &format!(
                "hydo-build: staged /bin/hydo-drive (sha256 {})",
                &fsx::sha(Path::new(&db))?[..16]
            ),
        );
    }
    if let Some(fc) = &fcbin {
        put_exec(fc, &r.join("bin/hydo_fc"))?;
    }
    if let Some(w) = &world {
        put_exec(w, &r.join("bin/hydo-world"))?;
        fsx::write_text(&r.join("etc/hydo/world.json"), &shell::world_config(&m))?;
    }
    let mut mods: Vec<&str> = Vec::new();
    if want_tc {
        mods.extend(NETMODS);
    }
    if iptables.is_some() {
        mods.extend(FCMODS);
    }
    if netns {
        mods.extend(NSMODS);
    }
    if overlay {
        mods.extend(OVERLAYMODS);
    }
    for md in mods {
        let mr = modroot.clone().unwrap_or_default();
        let f = Command::new("find")
            .arg(&mr)
            .arg("-name")
            .arg(format!("{md}.ko.xz"))
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| Fail::Exit(format!("hydo-build: cannot run find: {e}")))?;
        let mut src: Vec<String> = String::from_utf8_lossy(&f.stdout)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        if src.is_empty() {
            return Err(Fail::Exit(format!(
                "hydo-build: kernel module {md}.ko.xz not under {mr}"
            )));
        }
        src.sort();
        let dst = r.join("lib/modules").join(format!("{md}.ko"));
        let fo = std::fs::File::create(&dst).map_err(|e| io_fail("cannot write", &dst, e))?;
        let st = Command::new("xz")
            .arg("-dc")
            .arg(&src[0])
            .stdout(fo)
            .status()
            .map_err(|e| Fail::Exit(format!("hydo-build: cannot run xz: {e}")))?;
        if !st.success() {
            return Err(Fail::Exit(format!(
                "hydo-build: xz -dc {} failed ({})",
                src[0],
                image::exit_text(&st)
            )));
        }
    }
    stage_files(&m, manifest_path, &r, &|s| store.view(s).exists())?;
    default_etc(&r, &shell::default_hosts_for(&m, "x86_64"))?;
    default_resolv(&r, &m)?;
    let trust = tls_stage(&mut p.data, &tls_eps, &r, io)?;
    let tools = ShellTools {
        tc: if want_tc {
            format!("{}/bin/tc", iproute2.clone().unwrap_or_default())
        } else {
            String::new()
        },
        fc: iptables.as_ref().map(|i| {
            (
                "/bin/hydo_fc".to_string(),
                format!("{i}/bin/iptables-legacy"),
            )
        }),
        ip: netns.then(|| format!("{}/bin/ip", iproute2.clone().unwrap_or_default())),
    };
    write_compiled(ctx, p, manifest_path, &r, &tools, "x86_64")?;
    crate::step_time(ctx, io, "the root's files");
    let (bin, sha) = crate::agent::binary(ctx, bdir, false, io)?;
    crate::agent::install(&bin, &sha, &r, "/sbin/init", io)?;
    let variant = crate::record::kernel_variant(&m, &p.oci, "x86_64");
    let record = crate::record::record_of(&m, &p.oci, "x86_64", false);
    crate::record::write_inside(&r, &record)?;
    let cdir = bdir.join(format!("{out}-client"));
    if client {
        crate::client::stage_tree(&m, manifest_path, Some(&r), &cdir, "x86_64")?;
    } else {
        crate::stage::compose_stage(&m, &r)?;
    }
    // `writable: true` image services: their trees go onto the data partition (staged here)
    let dstage = bdir.join(format!("{out}-data"));
    if dstage.is_dir() {
        fsx::force_remove(&dstage)?;
    }
    let any_layer = p.oci.iter().any(|o| o.writable);
    if any_layer {
        fsx::makedirs(&dstage)?;
    }
    // Milestone 453 (tentative number): the unpacked layers kept in the build folder (the Linux
    // release's builds, where they were proved)
    let linux = matches!(ctx.release, Release::Linux { .. });
    let mut cache = if ctx.inputs.layer_cache && linux && !p.oci.is_empty() {
        crate::oci::LayerCache::new(&bdir.join("layers"), &r)
    } else {
        None
    };
    let (oci_meta, layer_meta) = crate::oci::stage_with(
        &mut p.oci,
        &r,
        Path::new(&busybox),
        &bdir.join(format!("{out}-oci-tmp")),
        netns,
        pyv::get(rootsec, "share_images")? == Some(&serde_json::Value::Bool(true)),
        any_layer.then_some(dstage.as_path()),
        trust.as_ref(),
        cache.as_mut(),
        io,
    )?;

    for w in crate::oci::ready_warnings(
        &p.oci,
        &r,
        &m,
        pyv::get(rootsec, "share_images")? == Some(&serde_json::Value::Bool(true)),
        any_layer.then_some(dstage.as_path()),
    ) {
        crate::errln(io, &format!("hydo-build: warning: {w}"));
    }
    for w in crate::oci::cpu_cache_warnings(
        &p.oci,
        &r,
        &m,
        pyv::get(rootsec, "share_images")? == Some(&serde_json::Value::Bool(true)),
        any_layer.then_some(dstage.as_path()),
    ) {
        crate::errln(io, &format!("hydo-build: warning: {w}"));
    }
    crate::step_time(ctx, io, "the images unpacked");
    if let Some(c) = &cache {
        c.prune();
        if ctx.inputs.times {
            crate::errln(
                io,
                &format!(
                    "hydo-build: layers: {} linked from the build folder's layers/, {} unpacked and kept there",
                    c.linked, c.kept
                ),
            );
        }
    }
    // root.fix_pyc (Milestone 202): Python's bytecode caches point at the fixed time below; on
    // unless the manifest says false (fingerprint epoch 2, Milestone 204)
    if pyv::get(rootsec, "fix_pyc")? != Some(&serde_json::Value::Bool(false)) {
        crate::pyc::fix_tree(&r, fsx::FIXED_MTIME)?;
        if any_layer {
            // the data disk keeps no file times (image::zero_times zeroes all four)
            crate::pyc::fix_tree(&dstage, 0)?;
        }
    }
    fsx::fix_mtimes(&r)?;
    if any_layer {
        fsx::fix_mtimes(&dstage)?;
    }

    crate::step_time(ctx, io, "the file times fixed");
    let ext4 = bdir.join(format!("{out}-ext4.img"));
    let data = bdir.join(format!("{out}-data.img"));
    let size = pyv::get(rootsec, "size_mib")?
        .map(|v| pyv::int(v, "root.size_mib"))
        .transpose()?
        .unwrap_or(0);
    let rmib: i128 = if size != 0 {
        size
    } else {
        let du = run_ok(Command::new("du").arg("-sm").arg(&r), "du -sm")?;
        let used: i128 = String::from_utf8_lossy(&du.stdout)
            .split_whitespace()
            .next()
            .and_then(|x| x.parse().ok())
            .ok_or_else(|| Fail::Exit("hydo-build: du -sm printed no size".into()))?;
        64.max((used * 13 / 10 + 63) / 64 * 64)
    };
    let dsec = section(&m, "data")?;
    let mut dmib = pyv::get(dsec, "size_mib")?
        .map(|v| pyv::int(v, "data.size_mib"))
        .transpose()?
        .unwrap_or(512);
    if any_layer {
        // the layers come on top of data.size_mib
        let du = run_ok(Command::new("du").arg("-sm").arg(&dstage), "du -sm")?;
        let used: i128 = String::from_utf8_lossy(&du.stdout)
            .split_whitespace()
            .next()
            .and_then(|x| x.parse().ok())
            .ok_or_else(|| Fail::Exit("hydo-build: du -sm printed no size".into()))?;
        let lmib = (used * 13 / 10 + 63) / 64 * 64;
        outln(
            io,
            &format!("hydo-build: writable layers {lmib} MiB on the data disk, besides data.size_mib {dmib}"),
        );
        dmib += lmib;
    }
    let uppers = p.oci.iter().filter(|o| o.overlay).count() as i128;
    if uppers > 0 {
        // Milestone 434: room for the changes of each `writable: overlay` service
        let umib = uppers * crate::oci::UPPER_MIB as i128;
        outln(
            io,
            &format!("hydo-build: overlay layers {umib} MiB on the data disk, besides data.size_mib {dmib}"),
        );
        dmib += umib;
    }
    let (p1, n1) = (2048u64, rmib as u64 * 2048);
    let (p2, n2) = (p1 + n1, dmib as u64 * 2048);
    let vols = volume_images(ctx, &mk, &m, &name, bdir, &format!("{out}-vol"))?;
    let cimg = bdir.join(format!("{out}-client.img"));
    let cmib = if client {
        let n = crate::client::mkfs_client(ctx, &mk, &name, &cdir, &cimg)?;
        fsx::force_remove(&cdir)?;
        n
    } else {
        0
    };
    crate::step_time(ctx, io, "the volumes and the client file system");
    // Milestone 392: the engines map at most disk_max_bytes(); a larger disk built, and the hvx
    // engine refused it at the boot with `HVX_SET_DISK: Invalid argument` (a root with two
    // Vikunja images and the Playwright image beside a data disk of 512 MiB)
    if (p2 + n2) * 512 + (cmib << 20) > image::disk_max_bytes() {
        return Err(Fail::Exit(format!(
            "hydo-build: the disk is {} MiB (root {rmib} MiB, data {dmib} MiB), more than the {} MiB \
             an engine maps; make data.size_mib smaller, or the services' images (root.share_images \
             shares the tree of services of one image)",
            (p2 + n2) / 2048,
            image::disk_max_bytes() >> 20
        )));
    }
    // Milestone 453 (tentative number): without volumes, on the Linux release, the root and data
    // file systems are made in their partitions of the disk file, with the bytes their files of
    // their own had; nothing is copied, and the disk is read once for its hashes below
    let in_place = vols.is_empty() && matches!(ctx.release, Release::Linux { .. });
    let (root_at, data_at) = if in_place {
        for f in [&ext4, &data] {
            // an earlier build's files of their own
            if f.exists() {
                std::fs::remove_file(f).map_err(|e| io_fail("cannot remove", f, e))?;
            }
        }
        let f = std::fs::File::create(&disk).map_err(|e| io_fail("cannot write", &disk, e))?;
        f.set_len((p2 + n2) * 512)
            .map_err(|e| io_fail("cannot size", &disk, e))?;
        (Some((&disk, p1 * 512)), Some((&disk, p2 * 512)))
    } else {
        (None, None)
    };
    match root_at {
        Some((d, at)) => image::mkfs_into(
            ctx,
            &mk,
            d,
            at,
            rmib as u64,
            &image::uuid_from(&name, "root"),
            &image::uuid_from(&name, "root-hash"),
            Some(&r),
            false,
        )?,
        None => image::mkfs(
            ctx,
            &mk,
            &ext4,
            rmib as u64,
            &image::uuid_from(&name, "root"),
            &image::uuid_from(&name, "root-hash"),
            Some(&r),
            false,
        )?,
    }
    let (rf, ra) = root_at.unwrap_or((&ext4, 0));
    crate::step_time(ctx, io, "the root file system (mke2fs)");
    if !oci_meta.is_empty() {
        crate::oci::fix_ext4(
            &oci_meta,
            &ctx.inputs.debugfs,
            &mke2fs,
            &faketime,
            rf,
            ra,
            io,
        )?;
    }
    crate::step_time(ctx, io, "the image files' owners and modes (debugfs)");
    match root_at {
        Some((d, at)) => image::zero_times_at(d, at, n1 * 512, false)?,
        None => image::zero_times(&ext4, false)?,
    }
    match data_at {
        Some((d, at)) => image::mkfs_into(
            ctx,
            &mk,
            d,
            at,
            dmib as u64,
            &image::uuid_from(&name, "data"),
            &image::uuid_from(&name, "data-hash"),
            any_layer.then_some(dstage.as_path()),
            true,
        )?,
        None => image::mkfs(
            ctx,
            &mk,
            &data,
            dmib as u64,
            &image::uuid_from(&name, "data"),
            &image::uuid_from(&name, "data-hash"),
            any_layer.then_some(dstage.as_path()),
            true,
        )?,
    }
    let (df, da) = data_at.unwrap_or((&data, 0));
    if any_layer {
        crate::oci::fix_ext4(
            &layer_meta,
            &ctx.inputs.debugfs,
            &mke2fs,
            &faketime,
            df,
            da,
            io,
        )?;
    }
    match data_at {
        Some((d, at)) => image::zero_times_at(d, at, n2 * 512, true)?,
        None => image::zero_times(&data, true)?,
    }
    crate::step_time(ctx, io, "the data file system");
    // Milestone 450 (tentative number): without volumes the disk is assembled in one pass that
    // also hashes the file systems and the disk (or, with a client partition, the part before
    // it), so nothing is read back; with volumes as before, the hashes in parallel
    let (kept, shas) = if vols.is_empty() {
        let observers = if client {
            crate::client::prefix_observers((p2 + n2) * 512, cmib)?
        } else {
            vec![image::WholeSha::boxed()]
        };
        let (parts, outs) = if in_place {
            // the partition table last: mke2fs has written only its own partitions
            image::write_mbr(&disk, &[(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)])?;
            let r = image::hash_disk_observed(
                &disk,
                &[(p1 * 512, n1 * 512), (p2 * 512, n2 * 512)],
                observers,
            )?;
            crate::step_time(ctx, io, "the disk hashed");
            r
        } else {
            let r = image::assemble_disk_observed(
                &disk,
                p2 + n2,
                &[(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)],
                &[(&ext4, p1), (&data, p2)],
                observers,
            )?;
            crate::step_time(ctx, io, "the disk assembled and hashed");
            r
        };
        let mut shas: Vec<(String, String)> = [&ext4, &data]
            .iter()
            .zip(parts)
            .map(|(p, h)| (fsx::basename_str(p), h))
            .collect();
        let kept = if client {
            let (k, disk_sha) = crate::client::append_x86_observed(&disk, &cimg, cmib, &outs)?;
            crate::step_time(ctx, io, "the client partition appended");
            shas.push((fsx::basename_str(&cimg), fsx::sha(&cimg)?));
            shas.push((fsx::basename_str(&disk), disk_sha));
            Some(k)
        } else {
            let d = outs
                .first()
                .and_then(|o| o.first())
                .cloned()
                .ok_or_else(|| Fail::Crash("the disk's hash thread gave no result".into()))?;
            shas.push((fsx::basename_str(&disk), d));
            None
        };
        (kept, shas)
    } else {
        let early = if client {
            image::Hashing::start(&[&ext4, &data, &cimg])
        } else {
            image::Hashing::start(&[&ext4, &data])
        };
        let v: Vec<(&Path, u64)> = vols.iter().map(|(p, n)| (p.as_path(), *n)).collect();
        image::assemble_disk_volumes(
            &disk,
            [(p1 as u32, n1 as u32), (p2 as u32, n2 as u32)],
            &[(&ext4, p1), (&data, p2)],
            &v,
            true,
        )?;
        for (p, n) in &vols {
            outln(
                io,
                &format!("hydo-build: {} (own file system, {n} MiB)", p.display()),
            );
        }
        crate::step_time(ctx, io, "the disk assembled");
        let (kept, disk_sha) = if client {
            let (k, sha) = crate::client::append_x86(&disk, &cimg, cmib)?;
            crate::step_time(ctx, io, "the client partition appended");
            (Some(k), sha)
        } else {
            (None, fsx::sha(&disk)?)
        };
        let mut shas = early.wait()?;
        shas.push((fsx::basename_str(&disk), disk_sha));
        (kept, shas)
    };
    outln(
        io,
        &format!(
            "hydo-build: {} (root {} MiB, data {} MiB{})",
            disk.display(),
            rmib,
            dmib,
            if client {
                format!(", client {cmib} MiB")
            } else {
                String::new()
            }
        ),
    );
    for (n, h) in &shas {
        outln(io, &format!("  sha256({n})={h}"));
    }
    crate::step_time(ctx, io, "the hashes");
    let io_kernel = record.proc_io();
    crate::record::write_sidecar(&disk, None, record, manifest_path, &p.oci, &shas, io)?;
    if variant.as_deref() == Some(hydo_image::kernels::CONTAINERS) {
        outln(
            io,
            &format!(
                "hydo-build: guest.kernel: containers: the KVM engine boots this image with its kernel for containers ({}); hvx boots its own kernel, which has those options, the network ones as modules that the image must load itself",
                if io_kernel {
                    "bzImage-kvm-containers-io"
                } else {
                    "bzImage-kvm-containers"
                }
            ),
        );
    }
    if !io_kernel {
        outln(
            io,
            "hydo-build: guest.proc_io: false: the KVM engine boots this image with its kernels of the fingerprint epoch 6, without /proc/<pid>/io; hvx boots its own kernel, which has the file",
        );
    }
    crate::contracts::write_plan(&m, manifest_path, &disk, io)?;
    crate::stage::write_regressions(&disk, &p.regressions, io)?;
    if let (Some(k), Some(mut kept)) = (key, kept) {
        kept.shas = shas[..2].to_vec();
        crate::client::write_record(bdir, out, "x86_64", &k, &kept)?;
    }
    Ok(())
}

/// Milestone 409: the build of an image whose inputs other than the client's files are the last
/// build's (`last`, with the same key): the client partition made from the client's tree, after
/// the last image's bytes. Ok(false) when the last image is not the one its record names.
#[allow(clippy::too_many_arguments)]
fn quick(
    ctx: &Ctx,
    p: &Prepared,
    manifest_path: &str,
    out: &str,
    bdir: &Path,
    mk: &MkfsTools,
    name: &str,
    disk: &Path,
    key: &str,
    last: &crate::client::Last,
    io: &mut Io,
) -> Result<bool, Fail> {
    let m = &p.data;
    let cdir = bdir.join(format!("{out}-client"));
    crate::client::stage_tree(m, manifest_path, None, &cdir, "x86_64")?;
    let cimg = bdir.join(format!("{out}-client.img"));
    let cmib = crate::client::mkfs_client(ctx, mk, name, &cdir, &cimg)?;
    fsx::force_remove(&cdir)?;
    let Some((dsha, next, read)) = crate::client::replace_x86(disk, last, &cimg, cmib)? else {
        return Ok(false);
    };
    if read {
        outln(
            io,
            &format!(
                "hydo-build: {} is not the file the last build wrote (or its client partition has \
                 another size): its kept part was read and checked against the record",
                disk.display()
            ),
        );
    }
    crate::client::write_record(bdir, out, "x86_64", key, &next)?;
    crate::client::reuse_line(io, disk, "the root, data and services' partitions are");
    outln(
        io,
        &format!(
            "hydo-build: {} ({} MiB kept, client {cmib} MiB)",
            disk.display(),
            last.prefix >> 20
        ),
    );
    let mut shas = last.shas.clone();
    shas.push((fsx::basename_str(&cimg), fsx::sha(&cimg)?));
    shas.push((fsx::basename_str(disk), dsha));
    for (n, h) in &shas {
        outln(io, &format!("  sha256({n})={h}"));
    }
    let record = crate::record::record_of(m, &p.oci, "x86_64", false);
    crate::record::write_sidecar(disk, None, record, manifest_path, &p.oci, &shas, io)?;
    crate::contracts::write_plan(m, manifest_path, disk, io)?;
    crate::stage::write_regressions(disk, &p.regressions, io)?;
    Ok(true)
}

#[cfg(test)]
mod guest_clock_tests {
    use super::guest_clock;
    use serde_json::json;

    /// Milestone 454: `guest.clock_jitter` and `guest.work_clock` are on only with `true`, so an
    /// image without them keeps its bytes.
    #[test]
    fn the_clock_keys_are_on_only_when_true() {
        use super::{clock_jitter, work_clock};
        for (k, f) in [
            (
                "clock_jitter",
                clock_jitter as fn(&serde_json::Value) -> bool,
            ),
            ("work_clock", work_clock),
        ] {
            assert!(!f(&json!({})));
            assert!(!f(&json!({"guest": {k: false}})));
            assert!(f(&json!({"guest": {k: true}})));
        }
    }

    /// Milestone 323: from the fingerprint epoch 5 an x86_64 image keeps time with its TSC
    /// unless `guest.exact_tick: false` says otherwise; the key itself writes `tsc` on any
    /// architecture, and an arm64 image without it writes nothing (hvx runs x86_64 only).
    #[test]
    fn the_key_and_its_default_choose_the_tsc_clock() {
        assert_eq!(guest_clock(&json!({}), "x86_64"), Some("tsc"));
        assert_eq!(guest_clock(&json!({"guest": {}}), "x86_64"), Some("tsc"));
        assert_eq!(
            guest_clock(&json!({"guest": {"exact_tick": true}}), "x86_64"),
            Some("tsc")
        );
        assert_eq!(
            guest_clock(&json!({"guest": {"exact_tick": false}}), "x86_64"),
            None
        );
        assert_eq!(guest_clock(&json!({}), "arm64"), None);
        assert_eq!(
            guest_clock(&json!({"guest": {"exact_tick": true}}), "arm64"),
            Some("tsc")
        );
    }
}
